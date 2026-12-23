// The enrollment grants one fixed, time-limited summary. No arguments,
// commands, credentials, addresses or collector settings come from the site.
package main

import (
	"bytes"
	"context"
	"crypto/tls"
	"encoding/hex"
	"encoding/json"
	"errors"
	"io"
	"log"
	"net"
	"net/http"
	"os"
	"path/filepath"
	"time"
)

const endpoint = "https://cluster.aglearn.ai/inventory/v1/"
const summarySocket = "/run/clusterpilot-services.sock"

type enrollment struct {
	Node, Profile, Token string
	Until                int64
}
type job struct {
	ID       string `json:"request_id"`
	Deadline int64  `json:"deadline"`
}

var invalid = errors.New("unavailable inventory enrollment")

func (g enrollment) valid(now int64) bool {
	b, err := hex.DecodeString(g.Token)
	return err == nil && len(b) == 32 && (g.Node == "A" || g.Node == "B" || g.Node == "C") && g.Profile == "owner"+g.Node &&
		g.Until > now && g.Until <= now+7*86400
}

func post(ctx context.Context, client *http.Client, g enrollment, path string, data []byte) (int, []byte) {
	req, err := http.NewRequestWithContext(ctx, "POST", endpoint+path, bytes.NewReader(data))
	if err != nil {
		return 0, nil
	}
	req.Header.Set("Content-Type", "application/json")
	req.Header.Set("Authorization", "Bearer "+g.Token)
	req.Header.Set("X-ClusterPilot-Node", g.Node)
	res, err := client.Do(req)
	if err != nil {
		return 0, nil
	}
	defer res.Body.Close()
	raw, err := io.ReadAll(io.LimitReader(res.Body, 513))
	if err != nil || len(raw) > 512 {
		return 0, nil
	}
	return res.StatusCode, raw
}

func sample(path string, g enrollment, j job) []byte {
	id, err := hex.DecodeString(j.ID)
	now := time.Now()
	if err != nil || len(id) != 16 || !g.valid(now.Unix()) || j.Deadline <= now.UnixMilli() ||
		j.Deadline > g.Until*1000 || j.Deadline > now.Add(16*time.Second).UnixMilli() {
		return nil
	}
	end := time.UnixMilli(j.Deadline)
	conn, err := net.DialTimeout("unix", path, min(time.Second, time.Until(end)))
	if err != nil {
		return nil
	}
	defer conn.Close()
	if conn.SetReadDeadline(end) != nil {
		return nil
	}
	// Activation alone is the request. Never forward any network bytes.
	data, err := io.ReadAll(io.LimitReader(conn, 262145))
	var check struct {
		Profile  string
		Observed int64
	}
	if err != nil || len(data) > 262144 || !time.Now().Before(end) || json.Unmarshal(data, &check) != nil ||
		check.Profile != g.Profile || check.Observed < now.Unix() || check.Observed > time.Now().Unix() {
		return nil
	}
	reply, err := json.Marshal(map[string]any{"request_id": j.ID, "services": json.RawMessage(data)})
	if err != nil {
		return nil
	}
	return reply
}

func run() error {
	if len(os.Args) != 1 {
		return invalid
	}
	b, err := os.ReadFile(filepath.Join(os.Getenv("CREDENTIALS_DIRECTORY"), "enrollment"))
	var g enrollment
	if err != nil || len(b) > 2048 || json.Unmarshal(b, &g) != nil {
		return invalid
	}
	if time.Now().Unix() >= g.Until {
		return nil
	}
	if !g.valid(time.Now().Unix()) {
		return invalid
	}
	ctx, cancel := context.WithDeadline(context.Background(), time.Unix(g.Until, 0))
	defer cancel()
	client := &http.Client{Timeout: 60 * time.Second, CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse },
		Transport: &http.Transport{TLSClientConfig: &tls.Config{MinVersion: tls.VersionTLS12}, IdleConnTimeout: 65 * time.Second,
			TLSHandshakeTimeout: 6 * time.Second, MaxResponseHeaderBytes: 16384, DisableCompression: true}}
	defer client.CloseIdleConnections()
	delay := time.Second
	for ctx.Err() == nil && g.valid(time.Now().Unix()) {
		code, data := post(ctx, client, g, "wait", nil)
		if code == 204 {
			delay = time.Second
			continue
		}
		var j job
		d := json.NewDecoder(bytes.NewReader(data))
		d.DisallowUnknownFields()
		if code != 200 || !json.Valid(data) || d.Decode(&j) != nil {
			select {
			case <-ctx.Done():
				return nil
			case <-time.After(delay):
			}
			delay = min(25*time.Second, delay*2)
			continue
		}
		delay = time.Second
		reply := sample(summarySocket, g, j)
		if reply == nil {
			log.Print("summary unavailable")
			continue
		}
		reportCtx, done := context.WithDeadline(ctx, time.UnixMilli(j.Deadline))
		status, _ := post(reportCtx, client, g, "receipt", reply)
		done()
		log.Printf("inventory node=%s request=%s delivered=%t", g.Node, j.ID, status == 204)
	}
	return nil
}
func main() {
	if err := run(); err != nil {
		log.Fatal(err)
	}
}
