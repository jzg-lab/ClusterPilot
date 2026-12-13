//go:build peer

package main

import (
	"context"
	"encoding/json"
	"encoding/pem"
	"net/http"
	"net/http/httptest"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"sync/atomic"
	"testing"
	"time"
)

// Retain the real waiting times and both user-facing clients. The stalled
// endpoint accepts TLS and receives the request but never returns its headers.
func TestSlowClients(t *testing.T) {
	dir := t.TempDir()
	agent := peerWrite(t, dir, "agent", []byte(strings.Repeat("a", 64)))
	service := strings.Repeat("b", 64)
	audit, err := openJournal(filepath.Join(dir, "controller.jsonl"))
	peerCheck(t, err)
	defer audit.Close()
	remote, err := openJournal(filepath.Join(dir, "node.jsonl"))
	peerCheck(t, err)
	defer remote.Close()
	ok := nodeHandler(service, remote)
	var slow atomic.Bool
	var stalls atomic.Int32
	target := httptest.NewTLSServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if slow.Load() {
			stalls.Add(1)
			<-r.Context().Done()
			return
		}
		ok.ServeHTTP(w, r)
	}))
	defer target.Close()
	cfg := controllerConfig{
		Agents: map[string]agentConfig{"management": {TokenFile: agent, Nodes: []string{"C"}}},
		Nodes: map[string]nodeConfig{"C": {
			Endpoint: target.URL, TokenFile: peerWrite(t, dir, "service", []byte(service)),
			CAFile: peerWrite(t, dir, "ca.pem", pem.EncodeToMemory(&pem.Block{Type: "CERTIFICATE", Bytes: target.Certificate().Raw})),
		}},
	}
	handler, err := cfg.handler(audit)
	peerCheck(t, err)
	server, err := listeningServer("127.0.0.1:7410", true)
	peerCheck(t, err)
	controller := httptest.NewUnstartedServer(handler)
	controller.Config.WriteTimeout = server.WriteTimeout
	controller.Start()
	defer controller.Close()
	t.Setenv("CLUSTERPILOT_AGENT_TOKEN_FILE", agent)
	t.Setenv("CLUSTERPILOT_CONTROLLER_PORT", strings.Split(controller.URL, ":")[2])
	t.Setenv("NO_PROXY", "127.0.0.1")
	clients := [][]string{{"python3", "-B", "tests/query_web.py"}, {"node", "pi/test-hostname.mjs"}}
	type reply struct {
		sample
		Error        string
		FailurePhase string     `json:"failure_phase"`
		LastSuccess  *time.Time `json:"last_success_at"`
	}
	run := func() []reply {
		ctx, cancel := context.WithTimeout(context.Background(), 18*time.Second)
		defer cancel()
		type result struct {
			out []byte
			err error
		}
		results := make([]chan result, len(clients))
		for i, args := range clients {
			ch := make(chan result, 1)
			results[i] = ch
			go func() {
				cmd := exec.CommandContext(ctx, args[0], args[1:]...)
				cmd.Stderr = os.Stderr
				out, err := cmd.Output()
				ch <- result{out, err}
			}()
		}
		answers := make([]reply, len(results))
		for i, ch := range results {
			res := <-ch
			peerCheck(t, res.err)
			peerCheck(t, json.Unmarshal(res.out, &answers[i]))
		}
		return answers
	}
	first := run()
	rows := events(t, audit.Name())
	if len(rows) != 2 || rows[1].SampledAt == nil {
		t.Fatal("missing baseline")
	}
	last := *rows[1].SampledAt
	if rows[0].SampledAt.After(last) {
		last = *rows[0].SampledAt
	}
	slow.Store(true)
	started := time.Now()
	failed := run()
	elapsed := time.Since(started)
	slow.Store(false)
	recovered := run()
	if stalls.Load() != 2 || elapsed < 8*time.Second {
		t.Fatalf("did not exercise real upstream timeout: %d stalls after %v", stalls.Load(), elapsed)
	}
	entries := map[string]event{}
	for _, row := range events(t, audit.Name()) {
		entries[row.RequestID] = row
	}
	if len(entries) != 6 {
		t.Fatal("expected six distinct audited requests")
	}
	for i, c := range clients {
		for _, r := range []reply{first[i], recovered[i]} {
			e := entries[r.RequestID]
			if e.Result != "ok" || r.Hostname == "" || e.SampledAt == nil || !e.SampledAt.Equal(r.SampledAt) {
				t.Fatalf("missing success: %s", c[0])
			}
			delete(entries, r.RequestID)
		}
		r := failed[i]
		e := entries[r.RequestID]
		if r.Error != "unreachable" || r.FailurePhase != "transport_timeout" || e.FailurePhase != r.FailurePhase || e.Result != r.Error || r.LastSuccess == nil || !r.LastSuccess.Equal(last) || e.LastSuccess == nil || !e.LastSuccess.Equal(last) || !recovered[i].SampledAt.After(last) {
			t.Fatalf("%s: failure or recovery mismatch: %+v", c[0], r)
		}
		delete(entries, r.RequestID)
		t.Logf("%s: %s -> %s (%s, last %s, pair elapsed %s) -> %s", c[0], first[i].RequestID, r.RequestID, r.Error, last.Format(time.RFC3339Nano), elapsed.Round(time.Millisecond), recovered[i].RequestID)
	}
}
