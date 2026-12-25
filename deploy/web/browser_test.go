package main

import (
	"bytes"
	"context"
	"encoding/json"
	"fmt"
	"io"
	"log"
	"net/http"
	"net/http/httptest"
	"os"
	"os/exec"
	"path/filepath"
	"strconv"
	"strings"
	"sync/atomic"
	"testing"
	"time"
)

// A loopback-only domain build, with no production identity, SSH or real nodes.
// The browser fixture uses a virtual authenticator scoped to localhost.
func TestBrowserLogin(t *testing.T) {
	if os.Getenv("CP_WEB_BROWSER") != "1" {
		t.Skip("set CP_WEB_BROWSER=1 after building ui/web-dist")
	}
	var reads atomic.Int32
	backend := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.URL.Path == "/api/services" && r.Header.Get("Authorization") == "Bearer local-test" {
			var body struct{ Node string }
			if json.NewDecoder(r.Body).Decode(&body) != nil || body.Node != "C" {
				t.Error("unexpected service scope")
				http.NotFound(w, r)
				return
			}
			sequence := reads.Add(1)
			if sequence == 2 {
				http.Error(w, "fixture unavailable", 503)
				return
			}
			respondJSON(w, map[string]any{"node": "C", "request_id": fmt.Sprintf("%032x", sequence),
				"services": map[string]any{"profile": "testC", "observed": time.Now().Unix(), "coverage": []any{map[string]any{"source": "compose", "ok": true, "count": 1}},
					"items": []any{map[string]any{"identity": "batch-one", "source": "compose", "scope": "photos", "role": "worker", "instances": 2, "running": 2, "state": "running"}}}})
			return
		}
		if r.URL.Path == "/api/projects" && r.Header.Get("Authorization") == "Bearer local-test" {
			now := time.Now().UTC()
			respondJSON(w, map[string]any{"source": "A", "agent": "management", "project": "ClusterPilot", "node": "C", "rows": []map[string]any{
				{"request_id": strings.Repeat("a", 32), "at": now, "sampled_at": now, "result": "ok", "change": "commit_changed", "revision": map[string]any{"branch": "main", "commit": strings.Repeat("e", 40)}},
				{"request_id": strings.Repeat("b", 32), "at": now.Add(-time.Minute), "result": "request_expired"},
			}})
			return
		}
		if r.URL.Path == "/api/revision" && r.Header.Get("Authorization") == "Bearer local-test" {
			respondJSON(w, map[string]any{"project": "ClusterPilot", "node": "C", "sampled_at": time.Now().UTC(),
				"request_id": strings.Repeat("a", 32), "revision": map[string]any{"branch": "main", "commit": strings.Repeat("e", 40)}})
			return
		}
		if r.URL.Path == "/api/resources" && r.Header.Get("Authorization") == "Bearer local-test" {
			var body struct{ Node string }
			if json.NewDecoder(r.Body).Decode(&body) != nil || (body.Node != "B" && body.Node != "C") {
				t.Error("resource read outside fixture grant")
				http.NotFound(w, r)
				return
			}
			respondJSON(w, map[string]any{"node": body.Node, "request_id": strings.Repeat(strings.ToLower(body.Node), 32),
				"sampled_at": time.Now().UTC(), "resources": map[string]any{
					"os": "linux", "arch": "x86_64", "cpu_threads": 4,
					"memory_total_bytes": 8 << 30, "memory_available_bytes": 3 << 30,
					"disk_total_bytes": 20 << 30, "disk_available_bytes": 12 << 30,
				}})
			return
		}
		if r.URL.Path != "/api/inventory" || r.Header.Get("Authorization") != "Bearer local-test" {
			http.NotFound(w, r)
			return
		}
		rows := []map[string]any{{
			"id": "C", "projects": []any{map[string]string{"project": "ClusterPilot", "node": "C"}}, "kind": "server", "agents": []string{"management"}, "link": "direct",
		}}
		if os.Getenv("CP_COGNITION_BROWSER") == "1" {
			rows[0]["resource_agents"] = []string{"management"}
			rows = append(rows, map[string]any{"id": "B", "kind": "server", "agents": []string{"management"},
				"resource_agents": []string{"management"}, "link": "relay"})
		}
		respondJSON(w, map[string]any{"source": "A", "agent": "management", "nodes": rows,
			"names": map[string]string{"C": "测试设备"}, "at": time.Now().Unix(), "observed_at": time.Now().Unix()})
	}))
	defer backend.Close()
	state := filepath.Join(t.TempDir(), "owner.json")
	var active atomic.Pointer[gateway]
	start := func() error {
		g := newGateway(backend.URL, "local-test")
		g.assets = os.DirFS("../../ui/web-dist")
		if os.Getenv("CP_COGNITION_BROWSER") == "1" {
			binary, err := filepath.Abs("../../node-rs/target/debug/clusterpilot-cognition")
			if err != nil {
				return err
			}
			g.cognition.binary = binary
			g.cognition.directory = "workspace"
			t.Cleanup(g.cognition.stop)
			if active.Load() != nil && os.Getenv("CP_FLEET_BROWSER") == "1" {
				testFleet(t, g)
				if os.Getenv("CP_HARNESS_TEST") == "1" {
					testProject(t, g, "")
				}
				if os.Getenv("CP_RECOVERY_BROWSER") == "1" {
					testRecovery(t, g)
				}
			} else if active.Load() != nil && os.Getenv("CP_INVENTORY_BROWSER") == "1" {
				until := time.Now().Unix() + 3*86400
				s := &serviceInventory{node: "C", auto: true, events: true, until: until, reader: cognitionReader{
					binary: filepath.Join(filepath.Dir(binary), "clusterpilot-services"), directory: "workspace",
					args: []string{"C", "testC", strconv.FormatInt(until, 10), t.TempDir()}}}
				if err := s.openSchedule(filepath.Join(t.TempDir(), "schedule.json"), "testC", time.Now().Unix()); err != nil {
					return err
				}
				g.services = s
				t.Cleanup(s.reader.stop)
			}
		}
		if err := g.sessions.openState(state); err != nil {
			return err
		}
		active.Store(g)
		return nil
	}
	if err := start(); err != nil {
		t.Fatal(err)
	}
	var site string
	web := httptest.NewUnstartedServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if "https://"+r.Host != site {
			http.NotFound(w, r)
			return
		}
		if r.Method == "POST" && r.Header.Get("Origin") == site {
			if r.URL.Path == "/fixture-restart" {
				if err := start(); err != nil {
					http.Error(w, "restart", 500)
					return
				}
				w.WriteHeader(http.StatusNoContent)
				return
			}
			r.Header.Set("Origin", origin)
		}
		r.Host = host
		active.Load().ServeHTTP(w, r)
	}))
	site = "https://" + strings.Replace(web.Listener.Addr().String(), "127.0.0.1", "localhost", 1)
	old := passkeys
	passkeys = newPasskeys("localhost", site)
	defer func() { passkeys = old }()
	// Ignore the local test server's self-signed TLS negotiation noise.
	web.Config.ErrorLog = log.New(io.Discard, "", 0)
	web.StartTLS()
	defer web.Close()
	ctx, cancel := context.WithTimeout(t.Context(), 90*time.Second)
	defer cancel()
	cli := exec.CommandContext(ctx, "node", "../../tests/check_web.cjs")
	s := active.Load().sessions
	input, _ := json.Marshal(map[string]string{"site": site, "ticket": s.handoff(time.Now()), "code": s.issue(time.Now())})
	cli.Stdin = bytes.NewReader(input)
	cli.Stdout = os.Stdout
	cli.Stderr = os.Stderr
	if err := cli.Run(); err != nil {
		t.Fatal(err)
	}
	web.Close()
	if os.Getenv("CP_INVENTORY_BROWSER") == "1" && reads.Load() != 3 {
		t.Fatal("unexpected service reads from settings or navigation", reads.Load())
	}
	checked := newSessions()
	if err := checked.openState(state); err != nil {
		t.Fatal(err)
	}
	if len(checked.state.Keys) != 0 || len(checked.state.Browsers) != 0 {
		t.Fatal("fixture login cleanup failed")
	}
}

// Run the scheduled path without any browser session. Only the internal UI
// fixture can supply a receipt. Revocation blocks even a scheduled read.
func TestBackgroundInventory(t *testing.T) {
	if os.Getenv("CP_INVENTORY_BROWSER") != "1" {
		t.Skip("build clusterpilot-services first")
	}
	var calls atomic.Int32
	backend := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.URL.Path != "/api/services" || r.Header.Get("Authorization") != "Bearer local-test" || r.Header.Get("Cookie") != "" {
			t.Error("unexpected request")
			http.NotFound(w, r)
			return
		}
		calls.Add(1)
		respondJSON(w, map[string]any{"node": "C", "request_id": strings.Repeat("8", 32),
			"services": map[string]any{"profile": "testC", "observed": time.Now().Unix(), "coverage": []any{map[string]any{"source": "docker", "ok": true, "count": 1}},
				"items": []any{map[string]any{"identity": "batch-one", "source": "docker", "scope": "docker", "role": "standalone", "instances": 1, "running": 1, "state": "running"}}}})
	}))
	defer backend.Close()
	binary, err := filepath.Abs("../../node-rs/target/debug/clusterpilot-services")
	if err != nil {
		t.Fatal(err)
	}
	g := newGateway(backend.URL, "local-test")
	until := time.Now().Unix() + 600
	s := &serviceInventory{node: "C", auto: true, until: until, reader: cognitionReader{binary: binary, directory: "workspace", args: []string{"C", "testC", strconv.FormatInt(until, 10), t.TempDir()}}}
	defer s.reader.stop()
	now := time.Now().Unix()
	if err := s.openSchedule(filepath.Join(t.TempDir(), "schedule.json"), "testC", now-86400); err != nil {
		t.Fatal(err)
	}
	reason, err := s.claimDue(now)
	if err != nil || reason != "schedule" {
		t.Fatal("could not reserve a missed read")
	}
	if !bytes.Contains(s.readSummary(g, "", reason), []byte("自检完成")) || s.view().Last.Outcome != "changed" {
		t.Fatal("no scheduled result")
	}
	if !bytes.Contains(s.owner(g, []byte(`"workspace"`), "test"), []byte("standalone")) {
		t.Fatal("missing inventory")
	}
	if !bytes.Contains(s.owner(g, []byte(`{"report":{}}`), "test"), []byte("denied")) {
		t.Fatal("accepted external report")
	}
	s.collect(g, "expired")
	s.collect(g, "")
	if reason, err := s.claimDue(now); err != nil || reason != "" {
		t.Fatal("duplicate scheduled read")
	}
	s.until = 1
	s.readSummary(g, "", "schedule")
	if calls.Load() != 1 {
		t.Fatal("expired read reached backend")
	}
}
