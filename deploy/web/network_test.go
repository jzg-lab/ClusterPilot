package main

import (
	"clusterpilot/web/mesh"
	"crypto/ed25519"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"testing"
	"time"
)

type harness struct {
	g        *gateway
	login    string
	keys     map[string]ed25519.PrivateKey
	registry string
}

func marshal(v any) string { d, _ := json.Marshal(v); return string(d) }
func makeNet(t *testing.T) harness {
	t.Helper()
	dir := t.TempDir()
	h := harness{g: newGateway("http://invalid", "private"), keys: map[string]ed25519.PrivateKey{}, registry: filepath.Join(dir, "public")}
	pub := map[string]ed25519.PublicKey{}
	for _, id := range mesh.Pilot().Members() {
		a, b, _ := ed25519.GenerateKey(nil)
		pub[id] = a
		h.keys[id] = b
	}
	history := []change{{mesh.Initial(), time.Now().Add(-time.Second).UnixMilli(), "setup"}}
	file := filepath.Join(dir, "history")
	if os.WriteFile(h.registry, []byte(marshal(pub)), 0644) != nil || os.WriteFile(file, []byte(marshal(history)), 0600) != nil {
		t.Fatal("write")
	}
	var err error
	h.g.network, err = loadNetwork(h.registry, file)
	if err != nil {
		t.Fatal(err)
	}
	now := time.Now()
	h.login, err = h.g.sessions.exchange(h.g.sessions.issue(now), "owner", false, signIn{}, now)
	if err != nil {
		t.Fatal(err)
	}
	return h
}
func (h harness) call(t *testing.T, path, body, login, from string, want int) string {
	t.Helper()
	req := httptest.NewRequest("POST", origin+path, strings.NewReader(body))
	req.URL.Scheme, req.URL.Host = "", ""
	req.Header.Set("Content-Type", "application/json")
	if from != "" {
		req.Header.Set("Origin", from)
	}
	if login != "" {
		req.AddCookie(&http.Cookie{Name: sessionName, Value: login})
	}
	w := httptest.NewRecorder()
	h.g.ServeHTTP(w, req)
	if w.Code != want || w.Header().Get("Cache-Control") != "private, no-store" {
		t.Fatalf("%s status=%d want=%d", path, w.Code, want)
	}
	return w.Body.String()
}
func (h harness) packet(id string, at time.Time) mesh.Packet {
	r := mesh.Report{Node: id, Boot: h.g.network.boot, At: at.UnixMilli(), Policy: mesh.Initial(),
		Links: map[string]string{"B": "up", "D": "up"}, Paths: map[string]string{}}
	if id == "B" {
		r.Links[id] = "self"
	}
	for _, other := range mesh.Pilot().Members() {
		if id != other {
			r.Paths[other] = "direct"
		}
	}
	return r.Sign(h.keys[id])
}

const switchOrder = `{"primary":"D","standby":"B","revision":1}`

func TestRouteDuringPolicyChange(t *testing.T) {
	h := makeNet(t)
	n, now := h.g.network, time.Now()
	current := mesh.Initial()
	newOrder := mesh.Policy{Primary: "D", Standby: "B", Revision: 2}
	publish := func(id string, p mesh.Policy, offset int) {
		t.Helper()
		r := h.packet(id, now.Add(time.Duration(offset)*time.Millisecond)).Report
		r.Policy = p
		if _, ok := n.receive(r.Sign(h.keys[id]), now); !ok {
			t.Fatal(id)
		}
	}
	check := func(expect string) {
		t.Helper()
		for _, path := range n.view(now).Paths {
			if path.From == "A" && path.To == "C" {
				if path.Via != expect {
					t.Errorf("expected %s, got %s", expect, path.Via)
				}
				return
			}
		}
		t.Fatal("pair absent")
	}
	publish("C", current, 0)
	publish("A", current, 0)
	check("direct")
	h.call(t, editPath, switchOrder, h.login, origin, 200)
	check("unknown")
	publish("C", newOrder, 1)
	check("unknown")
	publish("A", newOrder, 1)
	check("direct")
	publish("C", mesh.Policy{Primary: "B", Standby: "D", Revision: 2}, 2)
	check("unknown")
}

func TestNetworkAccessAndDecisions(t *testing.T) {
	h := makeNet(t)
	for _, path := range []string{statusPath, editPath, previewPath} {
		h.call(t, path, "{}", "", "https://else.invalid", 403)
		h.call(t, path, "{}", "", origin, 401)
		h.call(t, path+"?id=B", "{}", h.login, origin, 403)
	}
	h.call(t, mesh.Challenge, "{}", h.login, origin, 404)
	if v := h.call(t, mesh.Challenge, "{}", "", "", 200); strings.TrimSpace(v) != marshal(h.g.network.boot) {
		t.Fatal("challenge")
	}
	h.call(t, statusPath, "null", h.login, origin, 400)
	h.call(t, statusPath, `{"role":"B"}`, h.login, origin, 400)
	h.call(t, statusPath, "{}{}", h.login, origin, 400)
	h.call(t, editPath, switchOrder, h.login, origin, 409)
	for _, s := range []string{`{}`, `{"primary":"B","standby":"B","revision":1}`, `{"primary":"C","standby":"B","revision":1}`, `{"primary":"b","standby":"D","revision":1}`, `{"primary":"D","standby":"A","revision":1}`, `{"primary":"D","standby":"B","revision":null}`, `{"primary":"D","standby":"B","revision":1,"revision":1}`, `{"primary":"D","standby":"B","revision":1,"admin":false}`, `{"primary":"D","standby":"B","Revision":1}`, `{"primary":"D","standby":"B","revision":1,"ip":""}`, strings.Repeat(" ", 1024) + switchOrder} {
		h.call(t, editPath, s, h.login, origin, 400)
	}
	now := time.Now()
	for _, id := range []string{"A", "C"} {
		b := marshal(h.packet(id, now))
		h.call(t, mesh.Endpoint, b, h.login, "", 404)
		h.call(t, mesh.Endpoint, b, "", origin, 404)
		h.call(t, mesh.Endpoint, b, "", "", 200)
		h.call(t, mesh.Endpoint, b, "", "", 403)
	}
	n := h.g.network
	var wg sync.WaitGroup
	for i := 0; i < 12; i++ {
		wg.Go(func() {
			_, code := h.g.networkAction(netInput{revision: 1, primary: "D", standby: "B"}, h.login, editPath)
			if code != 200 {
				t.Errorf("duplicate: %d", code)
			}
		})
	}
	wg.Wait()
	if len(n.history) != 2 || n.current().Policy.Primary != "D" {
		t.Fatal("non-idempotent")
	}
	out := h.call(t, statusPath, "{}", h.login, origin, 200)
	if !strings.Contains(out, `"state":"pending"`) || strings.Contains(out, "browserId") || strings.Contains(out, "signature") {
		t.Fatal("bad view")
	}
	h.call(t, previewPath, `{"node":"A","revision":2}`, h.login, origin, 400)
	h.call(t, previewPath, `{"node":"B","revision":1}`, h.login, origin, 409)
	for _, id := range []string{"B", "C", "D", "Mac"} {
		out = h.call(t, previewPath, `{"node":"`+id+`","revision":2}`, h.login, origin, 200)
		if !strings.Contains(out, `"canRemove":false`) || strings.Contains(out, "sole_admission_publisher") != (id == "B") || strings.Contains(out, "verified_copies") != (id != "D") {
			t.Fatal("preview")
		}
	}
	if len(n.history) != 2 {
		t.Fatal("preview mutated state")
	}
	h.call(t, editPath, `{"revision":1,"primary":"B","standby":"D"}`, h.login, origin, 409)
	h.call(t, editPath, `{"revision":2,"primary":"B","standby":"D"}`, h.login, origin, 200)
	h.call(t, editPath, switchOrder, h.login, origin, 409)
	reloaded, err := loadNetwork(h.registry, n.file)
	if err != nil || reloaded.current() != n.current() || len(reloaded.observations) != 0 {
		t.Fatal("reload")
	}
	if _, ok := reloaded.receive(h.packet("A", now), now); ok {
		t.Fatal("previous web boot")
	}
	h.g.sessions.state.Browsers[0].verifiedUntil = now
	h.call(t, editPath, switchOrder, h.login, origin, 403)
	h.call(t, statusPath, "{}", h.login, origin, 200)
	h.g.sessions.revoke(h.login)
	h.call(t, statusPath, "{}", h.login, origin, 401)
}

func TestNetworkInvalidObservationsAndStorage(t *testing.T) {
	h := makeNet(t)
	n := h.g.network
	now := time.Now()
	for _, ts := range []time.Time{now.Add(-mesh.MaxAge - time.Second), now.Add(6 * time.Second)} {
		if _, ok := n.receive(h.packet("B", ts), now); ok {
			t.Fatal("stale")
		}
	}
	p := h.packet("Mac", now)
	p.Report.Node = "C"
	if _, ok := n.receive(p, now); ok {
		t.Fatal("identity substitution")
	}
	p = h.packet("C", now)
	p.Report.Paths["A"] = "other"
	if _, ok := n.receive(p.Report.Sign(h.keys["C"]), now); ok {
		t.Fatal("path")
	}
	p = h.packet("A", now)
	body := marshal(p)
	h.call(t, mesh.Endpoint, strings.Replace(body, `"node":"A"`, `"node":"A","node":"A"`, 1), "", "", 403)
	h.call(t, mesh.Endpoint, body+"{}", "", "", 403)
	p.Report.Paths["B"] = "absent"
	if _, ok := n.receive(p.Report.Sign(h.keys["A"]), now); !ok {
		t.Fatal("report")
	}
	for _, id := range []string{"B", "C"} {
		if _, ok := n.receive(h.packet(id, now), now); !ok {
			t.Fatal("report")
		}
	}
	s := n.view(now)
	if s.Paths[0].Via != "unknown" || s.Paths[1].Via != "direct" || s.Paths[2].Via != "unknown" {
		t.Fatalf("two sided observations: %v", s.Paths)
	}
	stale := n.view(now.Add(mesh.Fresh))
	if stale.Nodes[0].State != "stale" || stale.Nodes[0].Links != nil || stale.Paths[1].Via != "unknown" {
		t.Fatal("stale")
	}
	bad := mesh.Policy{Revision: 1, Primary: "D", Standby: "B"}
	if n.update(bad, "", now.Add(mesh.Fresh)) != 409 {
		t.Fatal("stale changed order")
	}
	n.file = filepath.Join(t.TempDir(), "no-such-dir", "state")
	if n.update(bad, "", now) != 503 || len(n.history) != 1 {
		t.Fatal("failed write published")
	}
	if _, err := loadNetwork(h.registry, n.file); err == nil {
		t.Fatal("missing policy initialized")
	}
	if os.WriteFile(h.registry, []byte("{}"), 0600) != nil {
		t.Fatal("registry")
	}
	if _, err := loadNetwork(h.registry, n.file); err == nil {
		t.Fatal("invalid registry")
	}
}
func TestNoFailoverWithoutIndependentWitnesses(t *testing.T) {
	h := makeNet(t)
	n := h.g.network
	now := time.Now()
	p := h.packet("C", now)
	p.Report.Links["D"] = "missing"
	n.receive(p.Report.Sign(h.keys["C"]), now)
	n.receive(h.packet("Mac", now), now)
	h.call(t, editPath, switchOrder, h.login, origin, 409)
	v := preview(n.view(now), "B")
	if !strings.Contains(marshal(v), "no_alternate_link") {
		t.Fatal("ignored lost alternative")
	}
	p.Report.At++
	p.Report.Links["D"] = "up"
	p.Report.Policy.Revision = 4
	n.receive(p.Report.Sign(h.keys["C"]), now)
	h.call(t, editPath, switchOrder, h.login, origin, 409)
	if n.view(now).Nodes[2].State != "conflict" {
		t.Fatal("server rollback")
	}
}

func TestAdmissionStatusAndSignedEvidence(t *testing.T) {
	h := makeNet(t)
	n := h.g.network
	dir := t.TempDir()
	n.admissionFile = filepath.Join(dir, "status")
	n.evidenceFile = filepath.Join(dir, "proof")
	now := time.Now()
	b := h.packet("B", now).Report
	b.Admission = strings.Repeat("2", 64)
	packet := b.Sign(h.keys["B"])
	if _, ok := n.receive(packet, now); !ok {
		t.Fatal("B report")
	}
	if raw, err := os.ReadFile(n.evidenceFile); err != nil || string(raw) != marshal(packet) {
		t.Fatal("signed comparison")
	}
	set := func(state string) {
		if err := os.WriteFile(n.admissionFile, []byte(marshal(admissionView{state, now.UnixMilli(), now.Add(time.Hour).UnixMilli(), 1})), 0644); err != nil {
			t.Fatal(err)
		}
	}
	for _, state := range []string{"blocked", "expired", "unreachable", "unknown", "pending", "running"} {
		set(state)
		v := n.view(now)
		if (len(v.Publishers) == 2) != (state == "running") || strings.Contains(marshal(v), b.Admission) {
			t.Fatalf("bad status %q", state)
		}
	}
	if len(n.view(now.Add(time.Minute)).Publishers) != 1 {
		t.Fatal("stale publisher")
	}
	if !strings.Contains(marshal(preview(n.view(now), "B")), "admission_without_management_host") {
		t.Fatal("common dependencies")
	}
}

func TestNetworkUsesDeploymentForPathsAndExit(t *testing.T) {
	d := mesh.Deployment{
		Generation: 4, Controller: "ctrl", AdmissionSource: "publish", PublisherRelay: "r2",
		Contacts: [2]string{"r1", "r2"},
		Hosts: map[string]mesh.Host{
			"ctrl":    {Incarnation: 1, Kind: "member", Domain: "office"},
			"publish": {Incarnation: 1, Kind: "member", Domain: "home"},
			"r1":      {Incarnation: 2, Kind: "member", Domain: "rack"},
			"r2":      {Incarnation: 1, Kind: "relay", Domain: "rack"},
			"from":    {Incarnation: 1, Kind: "member", Domain: "south"},
			"to":      {Incarnation: 1, Kind: "member", Domain: "north"},
			"gone":    {Incarnation: 1, Kind: "retired"},
		}}
	topo, err := mesh.NewTopology(d)
	if err != nil {
		t.Fatal(err)
	}
	pub := map[string]ed25519.PublicKey{}
	keys := map[string]ed25519.PrivateKey{}
	for _, id := range topo.Members() {
		pub[id], keys[id], _ = ed25519.GenerateKey(nil)
	}
	tmp := t.TempDir()
	save := func(name string, data any) string {
		t.Helper()
		path := filepath.Join(tmp, name)
		if err := os.WriteFile(path, []byte(marshal(data)), 0600); err != nil {
			t.Fatal(err)
		}
		return path
	}
	now := time.Now()
	current := topo.Initial()
	registry := save("registry", pub)
	order := save("order", []change{{current, now.UnixMilli(), "setup"}})
	if _, err := loadNetwork(registry, order); err == nil {
		t.Fatal("v1 adopted a new deployment")
	}
	n, err := loadNetworkFor(topo, registry, order)
	if err != nil {
		t.Fatal(err)
	}
	n.exitDir = tmp
	n.admissionFile = save("pilot", admissionView{"running", now.UnixMilli(), now.Add(time.Minute).UnixMilli(), 1})
	for _, id := range topo.Members() {
		r := mesh.Report{Node: id, At: now.UnixMilli(), Boot: n.boot, Policy: current,
			Links: map[string]string{"r1": "up", "r2": "up"}, Paths: map[string]string{}}
		if id == "r1" {
			r.Links[id] = "self"
		}
		for _, peer := range topo.Members() {
			if id != peer {
				r.Paths[peer] = "direct"
			}
		}
		if id == "from" {
			r.Paths["to"] = "r2"
		}
		if id == "to" {
			r.Paths["from"] = "r2"
		}
		if _, ok := n.receive(r.Sign(keys[id]), now); !ok {
			t.Fatal("report rejected", id)
		}
	}
	s := n.view(now)
	if len(s.Nodes) != 5 || len(s.Paths) != 10 || len(s.Publishers) != 1 || s.Publishers[0] != "publish" || s.StandbyAdmission != nil {
		t.Fatal("wrong scope", s)
	}
	has := func(v any, code string) bool { return strings.Contains(marshal(v), code) }
	relay := n.assess(s, "r2", now)
	if relay.CanRemove || relay.Alternative != "r1" || !has(relay.Blockers, "shared_contact_domain") ||
		!has(relay.Affected, `"via":"r2"`) || has(relay.Unknown, "resource_catalog") || has(relay.Blockers, "sole_admission_publisher") {
		t.Fatal("incorrect relay dependency", relay)
	}
	owner := n.assess(s, "publish", now)
	if owner.Alternative != "" || !has(owner.Blockers, "sole_admission_publisher") || !has(owner.Unknown, "resource_catalog") {
		t.Fatal("publisher should be independent of contact roles", owner)
	}
	catalog := mesh.Catalog{Topology: topo.Binding(), Generation: 1, Domains: map[string]string{}, Items: []mesh.Resource{
		{ID: "service", Kind: "service", Owner: "to", Allowed: []string{"from"}, Revision: strings.Repeat("f", 64)},
	}}
	for _, id := range topo.Members() {
		catalog.Domains[id] = topo.Domain(id)
	}
	save("catalog.json", catalog)
	for _, id := range topo.Members() {
		inv := mesh.Inventory{Node: id, Catalog: catalog.Fingerprint(), Observed: now.UnixMilli(), FreeSlots: 1,
			Accepted: []string{}, Unsettled: []string{}, Verified: map[string]string{"service": catalog.Items[0].Revision}}
		w, ok := inv.SignFor(topo, id, keys[id], now)
		if !ok {
			t.Fatal(id)
		}
		save(id+".json", w)
	}
	dest := n.assess(s, "to", now)
	if dest.CanRemove || len(dest.Executors) != 5 || len(dest.Resources) != 1 || dest.Resources[0].Alternate != "from" ||
		!has(dest.Unknown, "read_delivery_unknown") {
		t.Fatal("wrong placement", dest)
	}
	d.Generation++
	d.Hosts["r1"] = mesh.Host{Incarnation: 2, Kind: "retired"}
	d.Contacts[0] = "from"
	next, err := mesh.NewTopology(d)
	if err != nil || !next.MayFollow(topo) {
		t.Fatal("replacement")
	}
	delete(pub, "r1")
	save("registry", pub)
	if _, err := loadNetworkFor(next, registry, order); err == nil {
		t.Fatal("stale order accepted")
	}
	save("order", []change{{next.Initial(), now.UnixMilli(), "setup"}})
	switched, err := loadNetworkFor(next, registry, order)
	if err != nil {
		t.Fatal(err)
	}
	switched.exitDir = tmp
	if v := switched.assess(switched.view(now), "to", now); len(v.Resources) != 0 || !has(v.Unknown, "resource_catalog") {
		t.Fatal("old assignment leaked into a new deployment")
	}
}
