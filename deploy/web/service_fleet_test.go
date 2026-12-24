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

func testFleet(t *testing.T, g *gateway) (map[string]string, map[string]map[string]any) {
	t.Helper()
	return testFleetUntil(t, g, time.Now().Unix()+3*86400)
}

func testFleetUntil(t *testing.T, g *gateway, until int64) (map[string]string, map[string]map[string]any) {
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
	reports := map[string]map[string]any{}
	var records []any
	for _, m := range roster {
		node := m["node"].(string)
		m["until"] = int64(0)
		if node != "D" {
			m["until"] = until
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
		for i := 0; i < 90; i++ {
			unit(fmt.Sprintf("getty@tty%d.service", i), fmt.Sprintf("run-%s-%d", node, i), "inactive", 0)
		}
		for _, name := range []string{"systemd-journald", "docker", "nginx", "clusterpilot-inventory", "local-helper"} {
			unit(name+".service", "run-"+node+"-"+name, "running", 1)
		}
		unit("old-job.service", "old", "failed", 0)
		coverage = append(coverage, map[string]any{"source": "systemd", "ok": true, "count": len(rows)})
		if node != "A" {
			container := func(kind, scope, role, state string, running int) {
				rows = append(rows, map[string]any{"source": kind, "scope": scope, "role": role, "identity": "batch-" + node + "-" + scope + "-" + role, "instances": 2, "running": running, "state": state})
			}
			start := len(rows)
			container("compose", "gallery", "web", "running", 2)
			if node == "B" {
				for _, role := range []string{"backend", "redis", "postgres", "worker"} {
					container("compose", "gallery", role, "running", 2)
				}
				container("compose", "gallery", "migrate", "exited", 0)
				container("compose", "gallery-studio", "web", "running", 2)
				container("compose", "gallery-studio", "redis", "running", 2)
			}
			coverage = append(coverage, map[string]any{"source": "compose", "ok": true, "count": len(rows) - start})
			container("docker", "docker", "docker-worker", "running", 2)
			coverage = append(coverage, map[string]any{"source": "docker", "ok": true, "count": 1})
		}
		reports[node] = map[string]any{"profile": m["profile"], "observed": time.Now().Unix() - 3600, "coverage": coverage, "items": rows}
		records = append(records, map[string]any{"node": node, "request_id": hex.EncodeToString(randomBytes(16)), "services": reports[node]})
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
	if err = os.WriteFile(filepath.Join(site, "inventory.ready"), nil, 0600); err != nil {
		t.Fatal(err)
	}
	if err = g.enableFleet(site, dir); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(g.fleet.reader.stop)
	return secrets, reports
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
	secrets, _ := testFleet(t, g)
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
	if err = os.Remove(f.readyFile); err != nil {
		t.Fatal(err)
	}
	if !bytes.Contains(f.exchangeOwner([]byte(`"workspace"`)), []byte("inventories")) ||
		string(f.exchangeOwner([]byte(`{"service":{}}`))) != `{"error":"denied"}` {
		t.Fatal("unconfirmed upgrade must only allow reads")
	}
	if _, code := c.change(scheduleUpdate{v.Version, "device", &plan}, now.Unix()); code != 503 {
		t.Fatal("changed schedule before confirmation")
	}
	if reason, err := c.claimDue(v.Next); reason != "" || err == nil || c.view().Next != v.Next {
		t.Fatal("advanced schedule before confirmation")
	}
	if err = os.WriteFile(f.readyFile, nil, 0600); err != nil {
		t.Fatal(err)
	}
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

// All three schedules use the same local clock and the same SQLite file.
// Hold the jobs until all three are outstanding, then deliver out of order.
func TestFleetDailyChecks(t *testing.T) {
	if os.Getenv("CP_FLEET_BROWSER") != "1" {
		t.Skip("requires clusterpilot-services")
	}
	g := newGateway("", "")
	secrets, reports := testFleet(t, g)
	f := g.fleet
	type observation struct {
		Node, Request string
		LastRequest   string `json:"last_request"`
		Observed      int64
		Schedule      *scheduleView
	}
	read := func() map[string]observation {
		t.Helper()
		var ws struct{ Inventories []observation }
		if json.Unmarshal(f.owner(g, []byte(`"workspace"`), ""), &ws) != nil || len(ws.Inventories) != 4 {
			t.Fatal("missing fleet after concurrent checks")
		}
		result := make(map[string]observation)
		for _, v := range ws.Inventories {
			result[v.Node] = v
		}
		return result
	}
	before := read()
	shared := f.byNode["A"].scheduleState
	due := time.Now().Unix()
	shared.state.Lock()
	for key, d := range shared.book.Devices {
		d.Next = due
		shared.book.Devices[key] = d
	}
	shared.state.Unlock()
	for _, s := range shared.members {
		s.signal()
	}
	ids := map[string]string{}
	for _, n := range []string{"A", "B", "C"} {
		select {
		case j := <-f.byNode[n].peer.jobs:
			ids[n] = j.ID
		case <-time.After(5 * time.Second):
			t.Fatal("missing scheduled job", n)
		}
	}
	// C loses its standalone container source. B has one stopped unit.
	// The identical A report should only advance its receipt.
	c := reports["C"]
	items := c["items"].([]any)
	c["items"] = items[:len(items)-1]
	c["coverage"].([]any)[2] = map[string]any{"source": "docker", "count": 0, "ok": false}
	b := reports["B"]["items"].([]any)[0].(map[string]any)
	b["running"], b["state"] = 0, "inactive"
	for _, n := range []string{"C", "B", "A"} {
		reports[n]["observed"] = time.Now().Unix()
		body, _ := json.Marshal(map[string]any{"request_id": ids[n], "services": reports[n]})
		if collectorRequest(g, n, secrets[n], "receipt", body).Code != 204 {
			t.Fatal("missing receipt", n)
		}
	}
	// The receipt can be acknowledged before the workspace commits it.
	for _, s := range shared.members {
		s.collecting.Lock()
		s.collecting.Unlock()
	}
	after := read()
	if before["D"].Request == "" || before["D"] != after["D"] || after["D"].Schedule != nil || len(shared.members) != 3 {
		t.Fatal("changed snapshot-only observation")
	}
	for n, want := range map[string]string{"A": "unchanged", "B": "changed", "C": "partial"} {
		v := after[n]
		if v.Schedule == nil || v.Schedule.Next != due+86400 || v.Schedule.Last == nil {
			t.Fatalf("%s next schedule or outcome missing", n)
		}
		last := v.Schedule.Last
		if last.Source != "schedule" || last.Outcome != want || last.Request != ids[n] || v.Observed <= before[n].Observed {
			t.Fatalf("%s unexpected result %+v", n, last)
		}
		if want == "unchanged" {
			if v.Request != before[n].Request || v.LastRequest != ids[n] {
				t.Fatal("lost unchanged observation")
			}
		} else if v.Request != ids[n] {
			t.Fatal("crossed fleet receipts", n)
		}
	}
}

// Reopen a dated snapshot with all three acquisition grants already over.
// This exercises the real Rust --fleet path without changing a host clock.
func TestFleetAfterExpiry(t *testing.T) {
	if os.Getenv("CP_FLEET_BROWSER") != "1" {
		t.Skip("requires clusterpilot-services")
	}
	g := newGateway("", "")
	_, reports := testFleetUntil(t, g, time.Now().Unix()-1)
	f := g.fleet
	var ws struct {
		At          json.RawMessage
		Inventories []struct {
			Node, Request string
			Device        uint64
			Observed      int64
			Items, Asking []json.RawMessage
			Schedule      *scheduleView
		}
	}
	if json.Unmarshal(f.owner(g, []byte(`"workspace"`), ""), &ws) != nil || len(ws.Inventories) != 4 {
		t.Fatal("missing snapshots after expiry")
	}
	for _, s := range ws.Inventories {
		body, _ := json.Marshal(map[string]any{"inventory": map[string]any{"id": s.Device, "at": ws.At}})
		var detail struct{ Items []json.RawMessage }
		if s.Schedule != nil || len(s.Asking) != 0 || s.Observed != reports[s.Node]["observed"] || s.Items != nil ||
			json.Unmarshal(f.owner(g, body, ""), &detail) != nil || len(detail.Items) != len(reports[s.Node]["items"].([]any)) {
			t.Fatal("unexpected expired snapshot", s.Node)
		}
		check, _ := json.Marshal(map[string]any{"service": map[string]any{"op": "inspect", "at": ws.At, "device": s.Device, "request": s.Request, "projects": []int{}, "services": []int{}}})
		var answer struct{ Error string }
		if json.Unmarshal(f.exchangeOwner(check), &answer) != nil || answer.Error != "denied" {
			t.Fatal("expired device accepted a new read", s.Node)
		}
	}
}

// Same deployment label, different service identities. Selecting a subset
// must not overwrite prior choices, include stopped jobs, or cross devices.
func TestFleetAssignmentScope(t *testing.T) {
	if os.Getenv("CP_FLEET_BROWSER") != "1" {
		t.Skip("requires clusterpilot-services")
	}
	g := newGateway("", "")
	testFleet(t, g)
	call := func(body any) map[string]any {
		t.Helper()
		raw, _ := json.Marshal(body)
		var result map[string]any
		if err := json.Unmarshal(g.fleet.owner(g, raw, ""), &result); err != nil {
			t.Fatal(err)
		}
		return result
	}
	var stamp, device, receipt any
	var rows map[string]map[string]any
	refresh := func() {
		view := call("workspace")
		stamp = view["at"]
		rows = map[string]map[string]any{}
		for _, data := range view["inventories"].([]any) {
			scan := data.(map[string]any)
			node := scan["node"].(string)
			if node == "B" {
				device, receipt = scan["device"], scan["request"]
			}
			if _, ok := scan["items"]; ok {
				t.Fatal("unexpected detail on directory read")
			}
			detail := call(map[string]any{"inventory": map[string]any{"id": scan["device"], "at": stamp}})
			if detail["request"] != scan["request"] || detail["device"] != scan["device"] {
				t.Fatal("wrong detail")
			}
			for _, row := range detail["items"].([]any) {
				item := row.(map[string]any)
				rows[node+"/"+item["scope"].(string)+"/"+item["role"].(string)] = item
			}
		}
	}
	action := func(keys ...string) map[string]any {
		t.Helper()
		var services []any
		for _, key := range keys {
			if rows[key] == nil {
				t.Fatal("missing test service", key)
			}
			services = append(services, rows[key]["id"])
		}
		return map[string]any{"service": map[string]any{"op": "assign", "at": stamp, "device": device,
			"request": receipt, "projects": []int{1}, "services": services}}
	}
	refresh()
	selected := "B/gallery/web"
	for _, other := range []string{"C/gallery/web", "B/gallery/migrate", "B/gallery-studio/redis", "B/docker/docker-worker", "B/system/nginx.service", selected} {
		if call(action(selected, other))["error"] != "denied" {
			t.Fatal("mixed assignment", other)
		}
	}
	saved := action(selected, "B/gallery/backend")
	if result := call(saved); result["error"] != nil {
		t.Fatalf("assign %v", result["error"])
	}
	if call(saved)["error"] != "stale" {
		t.Fatal("expected current revision check")
	}
	refresh()
	if call(action(selected, "B/gallery/redis"))["error"] != "denied" {
		t.Fatal("included previously associated role")
	}
	for _, key := range []string{"B/gallery/web", "B/gallery/backend", "B/gallery/redis", "B/gallery/migrate", "B/gallery-studio/web", "C/gallery/web"} {
		want := 0
		if key == selected || key == "B/gallery/backend" {
			want = 1
		}
		if len(rows[key]["projects"].([]any)) != want || (rows[key]["receipt"] != nil) != (want > 0) {
			t.Fatal("wrong project or receipt", key)
		}
	}
	if call(action("B/gallery-studio/web", "B/gallery-studio/redis"))["error"] != nil {
		t.Fatal("could not select a different deployment explicitly")
	}
}
