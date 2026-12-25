package main

import (
	"bytes"
	"context"
	"crypto/sha256"
	"encoding/json"
	"fmt"
	"io"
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

func recoverySecret() string { return fmt.Sprintf("%x", randomBytes(32)) }

type rescueFixture struct {
	g                    *gateway
	b                    *rescue
	primary, standby     *httptest.Server
	owner                string
	local, first, second atomic.Int32
	asked                atomic.Int32
}

func recoverySetup(t *testing.T) *rescueFixture {
	t.Helper()
	if os.Getenv("CP_FLEET_BROWSER") != "1" {
		t.Skip("requires clusterpilot-services")
	}
	g := newGateway("", "")
	testFleet(t, g)
	return testRecovery(t, g)
}
func testRecovery(t *testing.T, g *gateway) *rescueFixture {
	t.Helper()
	x := &rescueFixture{g: g, owner: recoverySecret()}
	health := recoverySecret()
	// Every probe uses a real HTTPS request. Return a definite outage,
	// a stale challenge or an untrusted response from a particular route.
	healthCheck := func(mode *atomic.Int32) http.HandlerFunc {
		return func(w http.ResponseWriter, r *http.Request) {
			switch mode.Load() {
			case 1:
				w.Header().Set("X-CP-Primary", "A")
				w.Header().Set("X-CP-Probe", r.Header.Get("X-CP-Probe"))
				w.WriteHeader(503)
			case 2:
				w.WriteHeader(401)
			case 4:
				mode.Store(0) // The last direct check has recovered.
				w.Header().Set("X-CP-Primary", "A")
				w.Header().Set("X-CP-Probe", r.Header.Get("X-CP-Probe"))
				w.WriteHeader(503)
			case 3:
				w.Header().Set("X-CP-Probe", "old")
				w.WriteHeader(503)
			case 5:
				// The observer can answer B, but the primary does not answer it.
				<-r.Context().Done()
			default:
				r.Host = host
				g.ServeHTTP(w, r)
			}
		}
	}
	x.primary = httptest.NewTLSServer(healthCheck(&x.local))
	t.Cleanup(x.primary.Close)
	a := recoveryPeer{"A", x.primary.URL, health}
	witness := func(name string, mode *atomic.Int32) recoveryPeer {
		key := recoverySecret()
		site := httptest.NewTLSServer(healthCheck(mode))
		t.Cleanup(site.Close)
		var s *rescue
		endpoint := httptest.NewUnstartedServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
			x.asked.Add(1)
			s.ServeHTTP(w, r)
		}))
		u := "https://" + endpoint.Listener.Addr().String()
		var err error
		s, err = prepareRescue("witness", rescueConfig{Name: name, URL: u, Primary: a, Secret: key})
		if err != nil {
			t.Fatal(err)
		}
		s.client = recoveryClient()
		s.client.Transport = reroute{site.Client().Transport, site.Listener.Addr().String()}
		endpoint.StartTLS()
		t.Cleanup(endpoint.Close)
		return recoveryPeer{name, u, key}
	}
	witnesses := []recoveryPeer{witness("C", &x.first), witness("D", &x.second)}
	x.standby = httptest.NewUnstartedServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) { x.b.ServeHTTP(w, r) }))
	addr := "https://" + x.standby.Listener.Addr().String()
	key := recoverySecret()
	store := filepath.Join(t.TempDir(), "private")
	assets, _ := filepath.Abs("../../ui/web-dist")
	binary, _ := filepath.Abs(g.fleet.reader.binary)
	s, err := prepareRescue("rescue", rescueConfig{Name: "B", URL: addr, Secret: key, Primary: a, Witnesses: witnesses, Storage: store, Binary: binary, Assets: assets, Key: recoverySecret(), OwnerDigest: fmt.Sprintf("%x", sha256.Sum256([]byte(x.owner)))})
	if err != nil {
		t.Fatal(err)
	}
	x.b = s
	s.client.Transport = x.primary.Client().Transport
	x.standby.StartTLS()
	t.Cleanup(x.standby.Close)
	t.Cleanup(func() {
		if s.active != nil {
			s.active.close()
		}
	})
	config := filepath.Join(t.TempDir(), "backup.json")
	if privateJSON(config, backupConfig{IncludeProject: g.harness != nil, Primary: "A", Health: health, Targets: []recoveryPeer{{"B", addr, key}}}) != nil || g.prepareBackups(config) != nil {
		t.Fatal("backup config")
	}
	g.backup.client.Transport = x.standby.Client().Transport
	return x
}

// Model independent network paths without using a single shared verdict.
type reroute struct {
	base    http.RoundTripper
	address string
}

func (r reroute) RoundTrip(req *http.Request) (*http.Response, error) {
	request := req.Clone(req.Context())
	request.URL.Host = r.address
	return r.base.RoundTrip(request)
}

func (x *rescueFixture) view(t *testing.T, path, body, auth string, expected int) []byte {
	t.Helper()
	method := "GET"
	if body != "" {
		method = "POST"
	}
	req, _ := http.NewRequest(method, x.standby.URL+path, strings.NewReader(body))
	if auth != "" {
		req.SetBasicAuth("owner", auth)
	}
	if method == "POST" {
		req.Header.Set("Content-Type", "application/json")
		req.Header.Set("Origin", x.standby.URL)
	}
	res, err := x.standby.Client().Do(req)
	if err != nil {
		t.Fatal(err)
	}
	defer res.Body.Close()
	data, _ := io.ReadAll(res.Body)
	if res.StatusCode != expected {
		t.Fatalf("%s got %d want %d", path, res.StatusCode, expected)
	}
	return data
}

func TestColdStandby(t *testing.T) {
	x := recoverySetup(t)
	b, p := x.b, x.g.backup
	x.view(t, "/", "", "", 401)
	x.view(t, "/", "", "wrong", 401)
	b.check()
	if !bytes.Contains(x.view(t, "/?status", "", x.owner, 200), []byte("尚无备份")) {
		t.Fatal("status before first backup")
	}
	if b.report.State != "healthy" || x.asked.Load() != 0 {
		t.Fatal("fan out while healthy", b.report)
	}
	if err := p.run("save", "B", 1); err != nil {
		t.Fatal(err)
	}
	g := x.g
	grant := g.fleet.reader.read([]byte("{\"access\":{\"op\":\"grant\",\"client\":\"Codex\",\"seconds\":600,\"device\":31,\"services\":true}}\n"))
	var token struct{ Token string }
	if json.Unmarshal(grant, &token) != nil || len(token.Token) != 64 {
		t.Fatal("grant")
	}
	start := time.Now()
	p.tick()
	first := p.plan
	if first.Last == 0 || first.Sent == 0 || first.Verified == 0 || first.Next <= time.Now().Unix() {
		t.Fatalf("first backup failed: %+v", first)
	}
	t.Logf("backup first: %d bytes in %s", first.Sent, time.Since(start))
	p.tick()
	if p.plan != first {
		t.Fatal("ran twice before next scheduled time")
	}
	if err := p.executeJob(t, "B"); err != nil {
		t.Fatal(err)
	}
	if p.plan.Sent != 0 {
		t.Errorf("unchanged chunks resent: %d", p.plan.Sent)
	}
	if err := p.executeJob(t, "B"); err != nil {
		t.Fatal(err)
	}
	latest := p.plan.Last
	for i, days := range []int{6, 8} {
		if err := b.vault.prune(time.Now().Add(time.Duration(days) * 24 * time.Hour)); err != nil {
			t.Fatal(err)
		}
		if ids, err := b.vault.versions(); err != nil || len(ids) != 3-i {
			t.Fatal("unexpected versions after", days, "days", ids, err)
		}
	}
	manifest, err := b.vault.load(versionID(latest))
	if err != nil {
		t.Fatal(err)
	}
	for name, ids := range manifest.Files {
		for _, id := range ids {
			raw, e := b.vault.chunk(id)
			if e != nil || bytes.Contains(raw, []byte(token.Token)) || bytes.Contains(raw, []byte("assistant_grant")) || bytes.Contains(raw, []byte(fmt.Sprintf("%x", sha256.Sum256([]byte(token.Token))))) {
				t.Fatal("credential persisted", name)
			}
			bin, _ := os.ReadFile(filepath.Join(b.Storage, "chunks", id))
			if bytes.Contains(bin, []byte("ClusterPilot")) {
				t.Fatal("plaintext in storage")
			}
		}
	}
	if err = os.WriteFile(filepath.Join(b.Storage, "versions", versionID(latest)), []byte("truncated"), 0600); err != nil {
		t.Fatal(err)
	}
	x.local.Store(1)
	b.check()
	if x.asked.Load() != 0 || b.active != nil {
		t.Fatal("early activation")
	}
	x.first.Store(1)
	b.check()
	if x.asked.Load() != 2 || b.report.State != "partition" || b.active != nil {
		t.Fatal("other node can reach A", b.report)
	}
	x.second.Store(2)
	b.check()
	if b.report.State != "unknown" || b.active != nil || len(b.report.Votes) != 2 {
		t.Fatal("no reply counted as failure")
	}
	x.second.Store(3)
	b.check()
	if b.active != nil {
		t.Fatal("stale evidence")
	}
	x.second.Store(1)
	x.local.Store(4)
	b.check()
	if b.active != nil || b.report.State != "healthy" {
		t.Fatal("skipped final confirmation")
	}
	x.local.Store(1)
	b.check()
	if b.active != nil {
		t.Fatal("did not reset consecutive failure counter")
	}
	start = time.Now()
	b.check()
	if b.active == nil || b.report.State != "outage" || b.active.at >= latest {
		t.Fatal("failed to recover earlier generation", b.report)
	}
	t.Logf("all failed: restored previous snapshot and opened real reader in %s", time.Since(start))
	at := b.active.at
	b.check()
	if b.active.at != at {
		t.Fatal("restarted unnecessarily")
	}
	raw := x.view(t, "/api/cognition", `"workspace"`, x.owner, 200)
	if !bytes.Contains(raw, []byte(`"recovery"`)) || !bytes.Contains(raw, []byte(`"node":"D"`)) || bytes.Contains(raw, []byte(token.Token)) {
		t.Fatal("wrong snapshot")
	}
	x.view(t, "/api/cognition", `{"service":{"op":"inspect"}}`, x.owner, 403)
	x.view(t, "/api/cognition", `{"read":{},"service":{}}`, x.owner, 403)
	for _, path := range []string{"/api/chat/send", "/mcp", "/api/assistant", "/api/backup", "/api/pairing"} {
		x.view(t, path, "{}", x.owner, 403)
	}
	x.view(t, "/?status", "", "owner-mismatch", 401)
	if !bytes.Contains(x.view(t, "/api/recovery", "", x.owner, 200), []byte(fmt.Sprintf(`"snapshot":%d`, b.active.at))) {
		t.Fatal("missing active status")
	}
	tmp := b.active.dir
	x.local.Store(0)
	b.check()
	if b.active != nil || b.report.State != "healthy" {
		t.Fatal("did not stand down")
	}
	if bytes.Contains(x.view(t, "/api/recovery", "", x.owner, 200), []byte("snapshot")) {
		t.Fatal("stale active state")
	}
	if _, e := os.Stat(tmp); !os.IsNotExist(e) {
		t.Fatal("retained expanded data")
	}
}

func (b *backupManager) executeJob(t *testing.T, target string) error {
	t.Helper()
	b.mu.Lock()
	b.plan.Next = time.Now().Unix() - 1
	b.mu.Unlock()
	return b.run("due", target, 1)
}

func TestRecoveryRequiresIndependentWitnesses(t *testing.T) {
	x := recoverySetup(t)
	cfg := x.b.rescueConfig
	cfg.Key = recoverySecret()
	if _, err := prepareRescue("rescue", cfg); err == nil {
		t.Fatal("wrong key allowed to replace the backup")
	}
	cfg = x.b.rescueConfig
	cfg.Witnesses = append(cfg.Witnesses, cfg.Witnesses[0])
	if _, err := prepareRescue("rescue", cfg); err == nil {
		t.Fatal("duplicate witness")
	}
	cfg.Witnesses = nil
	if _, err := prepareRescue("rescue", cfg); err == nil {
		t.Fatal("empty observer set")
	}
	if err := x.g.backup.run("save", "https://other.invalid", 1); err == nil {
		t.Fatal("unapproved host")
	}
	q := question{fmt.Sprintf("%x", randomBytes(16)), "A", x.primary.URL}
	vote := x.b.Witnesses[0]
	vote.Secret = recoverySecret()
	if vote.ask(t.Context(), x.b.client, q) != unknown {
		t.Fatal("missing witness counted as down")
	}
	x.local.Store(1)
	x.first.Store(1)
	x.second.Store(1)
	x.b.check()
	x.b.check()
	if x.b.report.State != "unavailable" || x.b.active != nil {
		t.Fatal("served without a backup")
	}
}

func TestRecoveryContentAndRetention(t *testing.T) {
	x := recoverySetup(t)
	b, p, f := x.b, x.g.backup, x.g.fleet
	if p.run("save", "B", 1) != nil {
		t.Fatal("save")
	}
	p.tick()
	first := p.plan
	checked := b.vault.verified
	if checked.IsZero() || p.executeJob(t, "B") != nil || b.vault.verified != checked || p.plan.Sent != 0 {
		t.Fatal("idle data should not start a second reader")
	}
	read := func(req any) map[string]any {
		raw, _ := json.Marshal(req)
		var out map[string]any
		if data := f.exchangeOwner(raw); json.Unmarshal(data, &out) != nil || out["error"] != nil {
			t.Fatalf("read: %s", data)
		}
		return out
	}
	getB := func(root map[string]any) map[string]any {
		for _, row := range root["inventories"].([]any) {
			if r := row.(map[string]any); r["node"] == "B" {
				return r
			}
		}
		t.Fatal("missing B")
		return nil
	}
	root := read("workspace")
	query := func(root map[string]any) map[string]any {
		return map[string]any{"inventory": map[string]any{"at": root["at"], "id": 31}}
	}
	inventory := read(query(root))
	var service any
	for _, row := range inventory["items"].([]any) {
		m := row.(map[string]any)
		if m["scope"] == "gallery" && m["role"] == "web" {
			service = m["id"]
		}
	}
	if service == nil {
		t.Fatal("missing assignment candidate")
	}
	task := read(map[string]any{"service": map[string]any{"op": "assign", "at": root["at"], "device": 31, "request": getB(root)["request"], "services": []any{service}, "projects": []int{1}}})
	if task["task"] == nil {
		t.Fatal("no task")
	}
	before := read("workspace")
	original := read(query(before))
	settings := f.byNode["B"]
	v := settings.view()
	plan := v.Defaults
	plan.Minutes = 0
	if _, code := settings.change(scheduleUpdate{v.Version, "device", &plan}, time.Now().Unix()); code != 200 {
		t.Fatal("change")
	}
	if p.executeJob(t, "B") != nil || p.plan.Sent == 0 || p.plan.Sent >= first.Sent || !b.vault.verified.After(checked) {
		t.Fatal("new version was not verified")
	}
	t.Log("changed assignment and plan", first.Sent, "first bytes", p.plan.Sent, "new bytes, task", task["task"])
	raw, _ := os.ReadFile(settings.path)
	copy, err := b.vault.latest()
	if err != nil {
		t.Fatal(err)
	}
	defer copy.close()
	saved, e := os.ReadFile(filepath.Join(copy.dir, "schedule.json"))
	if e != nil || len(raw) == 0 || !bytes.Equal(raw, saved) {
		t.Fatal("schedule missing")
	}
	var recoveredRoot, detail map[string]any
	if json.Unmarshal(copy.reader.read([]byte("{\"owner\":\"workspace\"}\n")), &recoveredRoot) != nil {
		t.Fatal("bad restored root")
	}
	if getB(recoveredRoot)["request"] != getB(before)["request"] || getB(recoveredRoot)["until"] != float64(0) {
		t.Fatal("receipt or authorization")
	}
	req, _ := json.Marshal(map[string]any{"owner": query(recoveredRoot)})
	if json.Unmarshal(copy.reader.read(append(req, '\n')), &detail) != nil {
		t.Fatal("inventory")
	}
	want, _ := json.Marshal(original["items"])
	got, _ := json.Marshal(detail["items"])
	if !bytes.Equal(want, got) || !bytes.Contains(got, []byte(task["task"].(string))) {
		t.Fatal("assignment or receipt lost")
	}
	// A failed transfer cannot displace the last usable data.
	actual := p.plan.Last
	m, err := b.vault.load(versionID(actual))
	if err != nil {
		t.Fatal(err)
	}
	m.Created = time.Now().UnixMilli() + 10
	m.Files["members.json"][0] = recoverySecret()
	if b.vault.commit(m) == nil {
		t.Fatal("accepted incomplete data")
	}
	m.Created = time.Now().Add(time.Hour).UnixMilli()
	if m.valid("A") {
		t.Fatal("future timestamp")
	}
	if e = os.WriteFile(filepath.Join(b.Storage, "versions", versionID(actual)), []byte("broken"), 0600); e != nil {
		t.Fatal(e)
	}
	if p.executeJob(t, "B") != nil || p.plan.Last <= actual {
		t.Fatal("a damaged older version blocked a fresh backup")
	}
	restored, e := b.vault.latest()
	if e != nil {
		t.Fatal(e)
	}
	defer restored.close()
	if restored.at != p.plan.Last {
		t.Fatal("wrong version")
	}
}

func TestRecoveryOffline(t *testing.T) {
	x := recoverySetup(t)
	if err := x.g.backup.run("save", "B", 1); err != nil {
		t.Fatal(err)
	}
	x.g.backup.tick()
	if err := os.Remove(x.g.fleet.readyFile); err != nil {
		t.Fatal(err)
	}
	x.b.check()
	x.b.check()
	if x.b.report.Local != unknown || x.asked.Load() != 0 {
		t.Fatal("release window treated as outage")
	}
	x.primary.Close()
	// Two eight-second attempts must fit inside one twelve-second round.
	x.first.Store(5)
	x.second.Store(5)
	x.b.check()
	if x.asked.Load() != 0 || x.b.report.State != "checking" {
		t.Fatal("early activation")
	}
	x.b.check()
	if x.b.report.State != "outage" || x.b.active == nil || x.asked.Load() != 2 {
		t.Fatal("connection refusal not confirmed", x.b.report)
	}
	x.b.active.close()
	x.b.active = nil
	file := filepath.Join(t.TempDir(), "rescue.json")
	if err := privateJSON(file, x.b.rescueConfig); err != nil {
		t.Fatal(err)
	}
	for i := 1; i <= 2; i++ {
		if err := serveRescue("restore", file); err != nil {
			t.Fatal(err)
		}
		paths, err := filepath.Glob(filepath.Join(x.b.Storage, "restored-*", "data", "services.sqlite"))
		if err != nil || len(paths) != i {
			t.Fatal("missing or overwritten offline copy")
		}
	}
	if err := os.Chmod(file, 0644); err != nil || serveRescue("restore", file) == nil {
		t.Fatal("accepted readable credentials")
	}
}

func TestRecoveryClock(t *testing.T) {
	if os.Getenv("CP_RECOVERY_CLOCK") != "1" {
		t.Skip("three real one-minute intervals")
	}
	x := recoverySetup(t)
	if err := x.g.backup.run("save", "B", 1); err != nil {
		t.Fatal(err)
	}
	x.g.backup.tick()
	if x.g.backup.plan.Last == 0 {
		t.Fatal("missing snapshot")
	}
	ctx, cancel := context.WithCancel(t.Context())
	done := make(chan struct{})
	go func() {
		defer close(done)
		x.b.monitor(ctx)
	}()
	defer func() { cancel(); <-done }()
	wait := func(want string, calls int32, copies int) {
		t.Helper()
		deadline := time.Now().Add(75 * time.Second)
		for {
			x.b.mu.RLock()
			report := x.b.report
			x.b.mu.RUnlock()
			if report.State == want {
				dirs, err := filepath.Glob(filepath.Join(x.b.Storage, ".unpack-*"))
				if x.asked.Load() != calls || err != nil || len(dirs) != copies || (report.Snapshot != 0) != (copies == 1) {
					t.Fatalf("%+v with %d observer calls and %d expanded copies", report, x.asked.Load(), len(dirs))
				}
				return
			}
			if time.Now().After(deadline) {
				t.Fatalf("waiting for %s, got %+v", want, report)
			}
			time.Sleep(100 * time.Millisecond)
		}
	}
	wait("healthy", 0, 0)
	start := time.Now()
	x.local.Store(1)
	x.first.Store(1)
	x.second.Store(1)
	wait("checking", 0, 0)
	t.Logf("first failure after %s", time.Since(start))
	wait("outage", 2, 1)
	if !bytes.Contains(x.view(t, "/api/cognition", `"workspace"`, x.owner, 200), []byte(`"recovery"`)) {
		t.Fatal("standby workspace not served")
	}
	t.Logf("standby workspace after %s", time.Since(start))
	start = time.Now()
	x.local.Store(0)
	wait("healthy", 2, 0)
	x.view(t, "/api/cognition", `"workspace"`, x.owner, 404)
	t.Logf("standby closed and copy removed after %s", time.Since(start))
}

func TestRecoveryBrowser(t *testing.T) {
	if os.Getenv("CP_RECOVERY_BROWSER") != "1" {
		t.Skip("requires the owner web build")
	}
	x := recoverySetup(t)
	if x.g.backup.run("save", "B", 1) != nil {
		t.Fatal("backup plan")
	}
	x.g.backup.tick()
	x.local.Store(1)
	x.first.Store(1)
	x.second.Store(1)
	x.b.check()
	x.b.check()
	if x.b.active == nil {
		t.Fatal("not active")
	}
	ctx, cancel := context.WithTimeout(t.Context(), 60*time.Second)
	defer cancel()
	cmd := exec.CommandContext(ctx, "node", "../../tests/check_onboarding.cjs")
	raw, _ := json.Marshal(map[string]string{"site": x.standby.URL, "password": x.owner})
	cmd.Stdin = bytes.NewReader(raw)
	cmd.Stdout = os.Stdout
	cmd.Stderr = os.Stderr
	if err := cmd.Run(); err != nil {
		t.Fatal(err)
	}
}
