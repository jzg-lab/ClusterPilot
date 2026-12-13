package main

// A forwards a signed *public* roster. The controller cannot sign a device,
// choose a new destination via HTTP or turn a receipt into a read grant.
import (
	"bytes"
	"context"
	"crypto/rand"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"io"
	"log"
	"net/http"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"sync"
	"time"
)

type rosterConfig struct {
	File       string   `json:"file"`
	Recipients []string `json:"recipients"`
}
type rosterReceipt struct {
	Node    string `json:"node"`
	Version uint64 `json:"version"`
	Expires int64  `json:"expires_unix"`
	SHA256  string `json:"sha256"`
}

func (c *controller) prepareRoster(cfg *rosterConfig) error {
	if cfg == nil {
		return nil
	}
	if c.source != "A" || !filepath.IsAbs(cfg.File) || filepath.Clean(cfg.File) != cfg.File ||
		len(cfg.Recipients) == 0 || len(cfg.Recipients) > 32 {
		return errors.New("expected A and a local signed roster")
	}
	seen := map[string]bool{}
	for _, id := range cfg.Recipients {
		if id == "A" || !validID(id) || c.nodes[id].token == "" || seen[id] {
			return errors.New("invalid device recipient")
		}
		seen[id] = true
	}
	c.roster = cfg
	return nil
}

func readRoster(path, node string, now int64) ([]byte, rosterReceipt, error) {
	var empty rosterReceipt
	st, err := os.Lstat(path)
	if err != nil || !st.Mode().IsRegular() || st.Mode().Perm()&0022 != 0 || st.Size() > 65536 {
		return nil, empty, errors.New("unavailable public roster")
	}
	file, err := os.Open(path)
	if err != nil {
		return nil, empty, err
	}
	defer file.Close()
	opened, err := file.Stat()
	if err != nil || !os.SameFile(st, opened) || opened.Mode().Perm()&0022 != 0 {
		return nil, empty, errors.New("roster changed while opening")
	}
	raw, err := io.ReadAll(io.LimitReader(file, 65537))
	var msg struct {
		Signature string `json:"signature"`
		Body      struct {
			Roster struct {
				Version uint64 `json:"version"`
				Issued  int64  `json:"issued_unix"`
				Expires int64  `json:"expires_unix"`
			} `json:"roster"`
		} `json:"body"`
	}
	if err != nil || len(raw) > 65536 || json.Unmarshal(raw, &msg) != nil || msg.Signature == "" {
		return nil, empty, errors.New("invalid public roster")
	}
	g := msg.Body.Roster
	if g.Version == 0 || g.Issued <= 0 || g.Issued > now || g.Expires <= now || g.Expires-g.Issued > 604800 {
		return nil, empty, errors.New("invalid roster validity")
	}
	hash := sha256.Sum256(raw)
	return raw, rosterReceipt{node, g.Version, g.Expires, hex.EncodeToString(hash[:])}, nil
}

func (c controller) runRoster() func() {
	if c.roster == nil {
		return func() {}
	}
	ctx, cancel := context.WithCancel(context.Background())
	var wg sync.WaitGroup
	for _, recipient := range c.roster.Recipients {
		wg.Add(1)
		go func(node string) {
			defer wg.Done()
			var last string
			var next time.Time
			for ctx.Err() == nil {
				raw, want, err := readRoster(c.roster.File, node, time.Now().Unix())
				if err != nil {
					if last != "missing" {
						log.Printf("device roster unavailable for %s", node)
					}
					last = "missing"
				} else if want.SHA256 != last || time.Now().After(next) {
					if c.deliverRoster(ctx, raw, want) {
						last = want.SHA256
						next = time.Now().Add(15 * time.Minute)
					}
				}
				select {
				case <-ctx.Done():
					return
				case <-time.After(30 * time.Second):
				}
			}
		}(recipient)
	}
	return func() { cancel(); wg.Wait() }
}

func (c controller) deliverRoster(ctx context.Context, raw []byte, want rosterReceipt) bool {
	var nonce [16]byte
	if _, err := rand.Read(nonce[:]); err != nil {
		return false
	}
	id := hex.EncodeToString(nonce[:])
	ev := event{Source: "A", Agent: "controller", Node: want.Node, Action: "device_roster", RequestID: id, Result: "membership_unavailable", Roster: &want}
	target := c.nodes[want.Node]
	if target.joined(want.Node) {
		ev.Result = target.applyRoster(ctx, id, raw, want)
	}
	if err := c.audit.record(&ev); err != nil {
		log.Printf("device receipt unavailable %s", id)
		return false
	}
	return ev.Result == "ok"
}

func (n upstream) applyRoster(ctx context.Context, id string, raw []byte, want rosterReceipt) string {
	address := strings.TrimSuffix(n.url, "/v1/hostname") + "/v1/device-roster"
	req, err := http.NewRequestWithContext(ctx, http.MethodPost, address, bytes.NewReader(raw))
	if err != nil {
		return "node_error"
	}
	req.Header.Set("Content-Type", "application/json")
	req.Header.Set("Authorization", "Bearer "+n.token)
	req.Header.Set(requestIDHeader, id)
	req.Header.Set(deadlineHeader, strconv.FormatInt(time.Now().Add(readTimeout).UnixMilli(), 10))
	res, err := n.client.Do(req)
	if err != nil {
		status, _ := transportFailure(err)
		return status
	}
	defer res.Body.Close()
	data, err := io.ReadAll(io.LimitReader(res.Body, 4097))
	var ack struct {
		ID      string        `json:"request_id"`
		Receipt rosterReceipt `json:"roster"`
		Error   string        `json:"error"`
	}
	if err != nil || len(data) > 4096 || res.StatusCode != http.StatusOK ||
		json.Unmarshal(data, &ack) != nil || ack.ID != id || ack.Receipt != want || ack.Error != "" ||
		want.Expires <= time.Now().Unix() {
		return "unconfirmed"
	}
	return "ok"
}
