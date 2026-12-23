package main

import (
	"bytes"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"net/http/httptest"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

func testFleet(t *testing.T, g *gateway) map[string]string {
	t.Helper()
	site, dir := t.TempDir(), t.TempDir()
	binary, err := filepath.Abs("../../node-rs/target/debug/clusterpilot-services")
	if err != nil || os.Symlink(binary, filepath.Join(site, "clusterpilot-services")) != nil {
		t.Fatal("missing service reader")
	}
	config := filepath.Join(site, "enrollment.json")
	members, err := os.ReadFile("../peer/inventory/members.json")
	if err != nil {
		t.Fatal(err)
	}
	var roster []map[string]any
	if json.Unmarshal(members, &roster) != nil {
		t.Fatal("roster")
	}
	secrets := map[string]string{}
	var records []any
	for _, m := range roster {
		node := m["node"].(string)
		m["until"] = int64(0)
		if node != "D" {
			m["until"] = time.Now().Unix() + 3*86400
			secrets[node] = hex.EncodeToString(randomBytes(32))
			m["digest"] = fmt.Sprintf("%x", sha256.Sum256([]byte(secrets[node])))
		}
		var rows, coverage []any
		unit := func(name, identity, state string, running int) {
			rows = append(rows, map[string]any{"source": "systemd", "scope": "system", "role": name, "identity": identity, "instances": 1, "running": running, "state": state})
		}
		for name, id := range m["units"].(map[string]any) {
			unit(name, fmt.Sprintf("registered-%.0f", id), "running", 1)
		}
		for i := 0; i < 95; i++ {
			unit(fmt.Sprintf("common-%d.service", i), fmt.Sprintf("run-%s-%d", node, i), "running", 1)
		}
		unit("old-job.service", "old", "failed", 0)
		coverage = append(coverage, map[string]any{"source": "systemd", "ok": true, "count": len(rows)})
		if node != "A" {
			for _, kind := range []string{"compose", "docker"} {
				coverage = append(coverage, map[string]any{"source": kind, "ok": true, "count": 1})
				rows = append(rows, map[string]any{"source": kind, "scope": "test-" + node, "role": kind + "-worker", "identity": "batch-" + node + kind, "instances": 2, "running": 2, "state": "running"})
			}
		}
		records = append(records, map[string]any{"node": node, "request_id": hex.EncodeToString(randomBytes(16)), "services": map[string]any{
			"profile": m["profile"], "observed": time.Now().Unix() - 3600, "coverage": coverage, "items": rows}})
	}
	raw, _ := json.Marshal(roster)
	if err = os.WriteFile(config, raw, 0600); err != nil {
		t.Fatal(err)
	}
	seed, _ := json.Marshal(records)
	cmd := exec.Command(binary, "--seed", config, dir)
	cmd.Dir = "workspace"
	cmd.Stdin = bytes.NewReader(seed)
	if out, e := cmd.CombinedOutput(); e != nil {
		t.Fatalf("seed failed %v %s", e, out)
	}
	g.cognition.directory = "workspace"
	if err = g.enableFleet(site, dir); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(g.fleet.reader.stop)
	return secrets
}

func collectorRequest(g *gateway, node, secret, path string, body []byte) *httptest.ResponseRecorder {
	r := httptest.NewRequest("POST", origin+"/inventory/v1/"+path, bytes.NewReader(body))
	r.URL.Scheme, r.URL.Host = "", ""
	r.Header.Set("X-ClusterPilot-Node", node)
	r.Header.Set("Content-Type", "application/json")
	r.Header.Set("Authorization", "Bearer "+secret)
	w := httptest.NewRecorder()
	g.ServeHTTP(w, r)
	return w
}
func TestFleetTransport(t *testing.T) {
	g := newGateway("", "")
	secret := strings.Repeat("c", 64)
	digest := sha256.Sum256([]byte(secret))
	p := &servicePeer{node: "C", digest: digest[:], jobs: make(chan inventoryJob)}
	until := time.Now().Unix() + 30
	g.fleet = &serviceFleet{byNode: map[string]*serviceInventory{"C": {node: "C", peer: p, until: until}, "D": {node: "D"}}}
	for _, node := range []string{"B", "D"} {
		if collectorRequest(g, node, secret, "wait", nil).Code != 404 {
			t.Fatal("wrong node")
		}
	}
	if collectorRequest(g, "C", strings.Repeat("a", 64), "wait", nil).Code != 404 {
		t.Fatal("wrong collector")
	}
	result := make(chan json.RawMessage, 1)
	go func() { result <- p.fetch(until, func() bool { return true }) }()
	job := collectorRequest(g, "C", secret, "wait", nil)
	var j inventoryJob
	if job.Code != 200 || json.Unmarshal(job.Body.Bytes(), &j) != nil || len(j.ID) != 32 {
		t.Fatal("missing job")
	}
	packet := func(id string, at int64) int {
		body, _ := json.Marshal(map[string]any{"request_id": id, "services": map[string]any{"observed": at, "coverage": []any{map[string]any{"ok": true}}}})
		return collectorRequest(g, "C", secret, "receipt", body).Code
	}
	now := time.Now().Unix()
	if packet(strings.Repeat("0", 32), now) != 409 || packet(j.ID, now-90) != 409 || packet(j.ID, now) != 204 || packet(j.ID, now) != 409 {
		t.Fatal("deadline or duplicate not enforced")
	}
	var envelope struct{ Node string }
	if json.Unmarshal(<-result, &envelope) != nil || envelope.Node != "C" {
		t.Fatal("receipt lost")
	}
	g.fleet.byNode["C"].until = now - 1
	if collectorRequest(g, "C", secret, "wait", nil).Code != 404 {
		t.Fatal("expired grant")
	}
}

func TestFleetGraph(t *testing.T) {
	if os.Getenv("CP_FLEET_BROWSER") != "1" {
		t.Skip("requires clusterpilot-services")
	}
	g := newGateway("", "")
	secrets := testFleet(t, g)
	now := time.Now()
	login, err := g.sessions.exchange(g.sessions.issue(now), "local", false, signIn{}, now)
	if err != nil {
		t.Fatal(err)
	}
	f := g.fleet
	a, b, c, d := f.byNode["A"], f.byNode["B"], f.byNode["C"], f.byNode["D"]
	if d.active() || d.peer != nil || !a.active() || !b.active() || !c.active() {
		t.Fatal("wrong authorization")
	}
	v := c.view()
	plan := v.Defaults
	plan.Minutes = 720
	if _, code := c.change(scheduleUpdate{v.Version, "device", &plan}, now.Unix()); code != 403 {
		t.Fatal("over-grant")
	}
	plan.Minutes = 0
	if _, code := c.change(scheduleUpdate{v.Version, "device", &plan}, now.Unix()); code != 200 {
		t.Fatal("manual")
	}
	plan.Minutes = 1440
	plan.At = "12:30"
	if _, code := b.change(scheduleUpdate{b.view().Version, "default", &plan}, now.Unix()); code != 200 {
		t.Fatal("update global")
	}
	if a.view().Next != plan.first(now.Unix()) || a.view().Next != b.view().Next || c.view().Next != 0 {
		t.Fatal("shared schedule")
	}
	get := func(body any) map[string]any {
		bytes, _ := json.Marshal(body)
		var r map[string]any
		if json.Unmarshal(f.owner(g, bytes, login), &r) != nil {
			t.Fatal("invalid reply")
		}
		return r
	}
	view := get("workspace")
	byNode := map[string]map[string]any{}
	for _, s := range view["inventories"].([]any) {
		m := s.(map[string]any)
		byNode[m["node"].(string)] = m
	}
	if len(byNode) != 4 || byNode["D"]["schedule"] != nil || byNode["A"]["schedule"] == nil {
		t.Fatal("settings")
	}
	inspect := func(n string) map[string]any {
		return get(map[string]any{"service": map[string]any{"op": "inspect", "device": byNode[n]["device"], "at": view["at"], "request": byNode[n]["request"], "projects": []int{}, "services": []int{}}})
	}
	if inspect("D")["error"] != "denied" || get(map[string]any{"report": map[string]any{}})["error"] != "denied" {
		t.Fatal("owner supplied report")
	}
	done := make(chan int, 1)
	go func() {
		job := collectorRequest(g, "A", secrets["A"], "wait", nil)
		var j inventoryJob
		if job.Code != 200 || json.Unmarshal(job.Body.Bytes(), &j) != nil {
			done <- 0
			return
		}
		body, _ := json.Marshal(map[string]any{"request_id": j.ID, "services": map[string]any{"profile": "ownerA", "observed": time.Now().Unix(),
			"coverage": []any{map[string]any{"source": "systemd", "count": 1, "ok": true}}, "items": []any{map[string]any{"source": "systemd", "role": "clusterpilot-web.service", "scope": "system", "identity": "registered-4294967294", "instances": 1, "running": 1, "state": "running"}}}})
		done <- collectorRequest(g, "A", secrets["A"], "receipt", body).Code
	}()
	got := inspect("A")
	if <-done != 204 || got["complete"] != true || got["changed"] != true {
		t.Fatalf("live read failed %v", got)
	}
	if inspect("C")["error"] != "stale" {
		t.Fatal("old reference accepted")
	}
	if b.view().Last != nil || c.view().Last != nil || a.view().Last.Request != got["task"] {
		t.Fatal("crossed receipts")
	}
}
