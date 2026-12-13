package main

// An A-only management channel. No HTTP caller can request, extend, or choose a grant.
import (
	"bytes"
	"context"
	"crypto/ed25519"
	"crypto/rand"
	"encoding/base64"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"log"
	"net/http"
	"os"
	"strconv"
	"strings"
	"sync"
	"time"
)

const maxReadWindow = 7 * 24 * time.Hour
const windowDomain = "clusterpilot-read-window-v1\x00"

// Field order and ASCII IDs define the signed representation shared with Rust.
type windowScope struct {
	Node          string `json:"node"`
	Version       uint64 `json:"version"`
	Source        string `json:"source"`
	Agent         string `json:"agent"`
	ReadHostname  bool   `json:"read_hostname"`
	ReadResources bool   `json:"read_resources"`
}
type windowPlan struct {
	windowScope
	Withdraw bool `json:"withdraw,omitempty"`
}
type windowGrant struct {
	windowScope
	Issued  int64 `json:"issued_unix"`
	Expires int64 `json:"expires_unix"`
}
type signedWindow struct {
	Grant     windowGrant `json:"grant"`
	Signature string      `json:"signature"`
}

type windowReport struct {
	Scope       windowScope `json:"scope"`
	AttemptID   string      `json:"attempt_id,omitempty"`
	AttemptAt   int64       `json:"attempt_unix,omitempty"`
	Result      string      `json:"result"`
	ConfirmedID string      `json:"confirmed_id,omitempty"`
	ConfirmedAt int64       `json:"confirmed_unix,omitempty"`
	ReadUntil   int64       `json:"read_until_unix,omitempty"`
	Withdraw    bool        `json:"withdraw,omitempty"`
}

func generateWindowKey(path string) error {
	pub, priv, err := ed25519.GenerateKey(rand.Reader)
	if err != nil {
		return err
	}
	file, err := os.OpenFile(path, os.O_WRONLY|os.O_CREATE|os.O_EXCL, 0600)
	if err != nil {
		return err
	}
	defer file.Close()
	if _, err = fmt.Fprintln(file, hex.EncodeToString(priv.Seed())); err != nil {
		return err
	}
	if err = file.Sync(); err != nil {
		return err
	}
	_, err = fmt.Println(base64.StdEncoding.EncodeToString(pub))
	return err
}

func windowSigner(key ed25519.PrivateKey) func(windowGrant) signedWindow {
	return func(grant windowGrant) signedWindow {
		raw, _ := json.Marshal(grant)
		sig := ed25519.Sign(key, append([]byte(windowDomain), raw...))
		return signedWindow{grant, base64.StdEncoding.EncodeToString(sig)}
	}
}

func (c *controller) prepareWindows(cfg controllerConfig, load func(string) (string, error)) error {
	if len(cfg.ReadWindows) == 0 && cfg.ReadWindowSeedFile == "" {
		return nil
	}
	if c.source != "A" || len(cfg.ReadWindows) == 0 || cfg.ReadWindowSeedFile == "" {
		return errors.New("read windows require an explicit scope and dedicated signing key on A")
	}
	seen := map[[3]string]bool{}
	for _, p := range cfg.ReadWindows {
		key := [3]string{p.Node, p.Source, p.Agent}
		_, known := c.nodes[p.Source]
		if !known || seen[key] || c.nodes[p.Node].token == "" || !validID(p.Agent) || p.Source == "A" || p.Source == p.Node || p.Version == 0 || !(p.ReadResources || p.ReadHostname) {
			return errors.New("invalid or duplicate read window scope")
		}
		seen[key] = true
	}
	raw, err := load(cfg.ReadWindowSeedFile)
	if err != nil {
		return fmt.Errorf("read window key: %w", err)
	}
	seed, err := hex.DecodeString(raw)
	if err != nil || len(seed) != ed25519.SeedSize {
		return errors.New("invalid signing seed")
	}
	c.windows = cfg.ReadWindows
	c.signWindow = windowSigner(ed25519.NewKeyFromSeed(seed))
	return nil
}

func (c controller) windowReports(node string) []windowReport {
	var result []windowReport
	for _, plan := range c.windows {
		if plan.Node != node || !c.nodes[plan.Source].joined(plan.Source) {
			continue
		}
		c.audit.mu.Lock()
		item, ok := c.audit.windows[plan.windowScope]
		c.audit.mu.Unlock()
		if !ok {
			item = windowReport{Scope: plan.windowScope, Result: "pending"}
		}
		if item.Withdraw != plan.Withdraw {
			item.Result = "pending"
			item.Withdraw = plan.Withdraw
		}
		result = append(result, item)
	}
	return result
}

func (c controller) runWindows() func() {
	ctx, cancel := context.WithCancel(context.Background())
	var wg sync.WaitGroup
	for _, plan := range c.windows {
		wg.Add(1)
		go func() {
			defer wg.Done()
			for ctx.Err() == nil {
				delay := 15 * time.Minute
				if !c.sendWindow(ctx, plan) {
					delay = time.Minute
				}
				select {
				case <-ctx.Done():
					return
				case <-time.After(delay):
				}
			}
		}()
	}
	return func() { cancel(); wg.Wait() }
}

func (c controller) sendWindow(ctx context.Context, p windowPlan) bool {
	c.audit.mu.Lock()
	report, known := c.audit.windows[p.windowScope]
	c.audit.mu.Unlock()
	if !known {
		report.Scope = p.windowScope
	}
	id := make([]byte, 16)
	if _, err := rand.Read(id); err != nil {
		return false
	}
	now := time.Now().UTC()
	report.AttemptID = hex.EncodeToString(id)
	report.AttemptAt = now.Unix()
	report.Withdraw = p.Withdraw
	report.Result = "membership_unavailable"
	target := c.nodes[p.Node]
	if target.joined(p.Node) && (p.Withdraw || c.nodes[p.Source].joined(p.Source)) {
		// Leave two seconds for clock skew. Never extend the original expiry on retry.
		issued := now.Unix() - 2
		grant := windowGrant{p.windowScope, issued, issued + int64(maxReadWindow/time.Second)}
		if p.Withdraw {
			grant.Expires = 0
		}
		signed := c.signWindow(grant)
		end, status := target.sendConfirmation(ctx, report.AttemptID, signed)
		report.Result = status
		if status == "ok" {
			report.ReadUntil = end
			report.ConfirmedID = report.AttemptID
			report.ConfirmedAt = grant.Issued
		}
	}
	entry := event{Source: "A", Agent: "controller", Node: p.Node, Action: "read_window", RequestID: report.AttemptID, Result: report.Result, Window: &report}
	if err := c.audit.record(&entry); err != nil {
		log.Printf("window receipt unavailable %s", entry.RequestID)
		return false
	}
	return report.Result == "ok"
}

func (n upstream) sendConfirmation(ctx context.Context, id string, signed signedWindow) (int64, string) {
	raw, _ := json.Marshal(signed)
	address := strings.TrimSuffix(n.url, "/v1/hostname") + "/v1/read-windows"
	req, err := http.NewRequestWithContext(ctx, http.MethodPost, address, bytes.NewReader(raw))
	if err != nil {
		return 0, "node_error"
	}
	req.Header.Set("Authorization", "Bearer "+n.token)
	req.Header.Set("Content-Type", "application/json")
	req.Header.Set(requestIDHeader, id)
	req.Header.Set(deadlineHeader, strconv.FormatInt(time.Now().Add(readTimeout).UnixMilli(), 10))
	res, err := n.client.Do(req)
	if err != nil {
		status, _ := transportFailure(err)
		return 0, status
	}
	defer res.Body.Close()
	data, err := io.ReadAll(io.LimitReader(res.Body, 4097))
	var result struct {
		RequestID string      `json:"request_id"`
		Grant     windowGrant `json:"grant"`
		ReadUntil *int64      `json:"read_until_unix"`
		Error     string      `json:"error"`
	}
	if err != nil || len(data) > 4096 || json.Unmarshal(data, &result) != nil || result.RequestID != id {
		return 0, "unconfirmed"
	}
	if res.StatusCode != http.StatusOK {
		switch result.Error {
		case "read_window_conflict", "invalid_read_window", "clock_uncertain", "read_window_withdrawn", "request_expired", "read_window_expired":
			return 0, result.Error
		}
		return 0, "unconfirmed"
	}
	if result.Grant != signed.Grant || result.Error != "" || result.ReadUntil == nil || *result.ReadUntil > signed.Grant.Expires ||
		(signed.Grant.Expires != 0 && *result.ReadUntil <= signed.Grant.Issued) || *result.ReadUntil < 0 {
		return 0, "unconfirmed"
	}
	return *result.ReadUntil, "ok"
}
