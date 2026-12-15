package main

import (
	"crypto/ed25519"
	"encoding/json"
	"errors"
	"io"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"testing"
	"time"

	"clusterpilot/web/mesh"
)

type rosterLab struct {
	harness
	pin                     mesh.RosterPin
	root                    ed25519.PrivateKey
	initial                 mesh.Roster
	keysByNode              map[string]ed25519.PrivateKey
	trust, state, candidate string
}

func storeRosterFixture(t *testing.T, path string, v any) {
	t.Helper()
	if err := os.WriteFile(path, []byte(marshal(v)), 0600); err != nil {
		t.Fatal(err)
	}
}

func makeRosterLab(t *testing.T) rosterLab {
	return newRosterLab(t, "island", []string{"owner", "west", "east", "reader"})
}

func newRosterLab(t *testing.T, network string, ids []string) rosterLab {
	t.Helper()
	d := t.TempDir()
	owner, front, relay := ids[0], ids[1], ids[2]
	pub, priv, _ := ed25519.GenerateKey(nil)
	h := rosterLab{harness: makeNet(t), pin: mesh.RosterPin{Network: network, Controller: owner, Authority: pub}, root: priv,
		keysByNode: map[string]ed25519.PrivateKey{}, trust: filepath.Join(d, "pin"), state: filepath.Join(d, "ledger"), candidate: filepath.Join(d, "candidate")}
	r := mesh.Roster{Network: network, Deployment: mesh.Deployment{Generation: 1, Controller: owner, Contacts: [2]string{front, relay},
		AdmissionSource: front, PublisherRelay: relay, Hosts: map[string]mesh.Host{relay: {Kind: "relay", Incarnation: 1, Domain: "lab"}}},
		ReportKeys: map[string]ed25519.PublicKey{}}
	for _, id := range ids {
		if id == relay {
			continue
		}
		r.Deployment.Hosts[id] = mesh.Host{Incarnation: 1, Kind: "member", Domain: "lab"}
		r.ReportKeys[id], h.keysByNode[id], _ = ed25519.GenerateKey(nil)
	}
	h.initial = r
	storeRosterFixture(t, h.trust, h.pin)
	storeRosterFixture(t, h.state, rosterState{Active: r.Sign(priv)})
	h.reload(t)
	return h
}

// The optional live-enrollment lab supplies only disposable identifiers.
// It does not pass any device secrets or run an external owner endpoint.
func TestRosterJoinCohort(t *testing.T) {
	raw := os.Getenv("CP_ROSTER_LAB")
	if raw == "" {
		t.Skip("run the isolated owner-enrollment trial")
	}
	var data struct {
		Network string
		IDs     []string
	}
	if json.Unmarshal([]byte(raw), &data) != nil || !strings.HasPrefix(data.Network, "cp-lab-") || len(data.IDs) != 8 {
		t.Fatal("invalid local cohort")
	}
	h := newRosterLab(t, data.Network, data.IDs[:6])
	h.g.network = nil
	for _, id := range data.IDs[6:] {
		r, cmd := h.stage(t, id)
		if proposal := h.status(t).Candidate; proposal == nil || proposal.Member.Node != id || proposal.Mark != r.Mark() {
			t.Fatal("unrecognized enrollment")
		}
		h.call(t, rosterApprovePath, cmd, h.login, origin, 200)
		h.reload(t)
	}
	dir := t.TempDir()
	for _, id := range data.IDs[4:] {
		member := mesh.RosterCopy{Node: id, Incarnation: 1}
		path := filepath.Join(dir, id)
		if member.Sync(h.pin, h.keysByNode[id], h.exchange(t), func(c mesh.RosterCopy) error {
			return writePrivate(path, []byte(marshal(c)))
		}) != nil {
			t.Fatal("member confirmation failed")
		}
	}
	h.reload(t)
	r := h.g.roster.state
	if len(r.Receipts) != 4 || len(r.Changes) != 2 || len(r.Active.Roster.Deployment.Hosts) != 8 {
		t.Fatal("cohort evidence incomplete")
	}
	for _, id := range data.IDs[4:] {
		if r.Receipts[id].Report.Stored != r.Active.Roster.Mark() {
			t.Fatal("missing current confirmation")
		}
	}
	t.Logf("cohort confirmed %s %s %s %s", data.Network, data.IDs[6], data.IDs[7], r.Active.Roster.Mark().Digest)
}

func (h rosterLab) reload(t *testing.T) {
	t.Helper()
	h.g.roster = loadRoster(h.trust, h.state, h.candidate)
	if h.g.roster == nil {
		t.Fatal("cannot reopen comparison ledger")
	}
}

func (h rosterLab) stage(t *testing.T, id string) (mesh.Roster, string) {
	t.Helper()
	pub, priv, _ := ed25519.GenerateKey(nil)
	h.keysByNode[id] = priv
	next, ok := h.g.roster.state.Active.Roster.Add(id, "lab", pub)
	if !ok {
		t.Fatal("proposal")
	}
	storeRosterFixture(t, h.candidate, next.Sign(h.root))
	return next, marshal(map[string]any{"revision": next.Deployment.Generation - 1, "digest": next.Mark().Digest})
}

func (h rosterLab) status(t *testing.T) rosterView {
	t.Helper()
	var v rosterView
	body := h.call(t, rosterStatusPath, "{}", h.login, origin, 200)
	if json.Unmarshal([]byte(body), &v) != nil || !v.ComparisonOnly || strings.Contains(body, "reportKeys") ||
		strings.Contains(body, "signature") || strings.Contains(body, "browserId") {
		t.Fatal("unexpected public status")
	}
	return v
}

func (h rosterLab) exchange(t *testing.T) func(string, any, any) bool {
	return func(path string, in, out any) bool {
		raw := h.call(t, path, marshal(in), "", "", 200)
		return mesh.DecodeRoster([]byte(raw), out) == nil
	}
}

func TestRosterApprovalAndDelivery(t *testing.T) {
	h := makeRosterLab(t)
	folder := t.TempDir()
	reader := mesh.RosterCopy{Node: "reader", Incarnation: 1}
	save := func(c mesh.RosterCopy) error { return writePrivate(filepath.Join(folder, c.Node), []byte(marshal(c))) }
	if err := reader.Sync(h.pin, h.keysByNode["reader"], h.exchange(t), save); err != nil {
		t.Fatal(err)
	}
	oldProof := h.g.roster.state.Receipts["reader"]
	if oldProof.Report.Stored != h.initial.Mark() {
		t.Fatal("initial receipt")
	}
	id := "new-" + randomID(10)
	next, cmd := h.stage(t, id)
	v := h.status(t)
	if v.Proposal != "pending" || v.Candidate.Member.Node != id || v.Candidate.Mark != next.Mark() ||
		len(v.Members) != 3 || v.Candidate.Member.SavedAt != 0 {
		t.Fatal("new device was treated as active")
	}
	request := mesh.RosterReport{Network: h.pin.Network, Node: id, Incarnation: 1, Boot: h.g.roster.boot, At: time.Now().UnixMilli()}
	h.call(t, mesh.RosterEndpoint, marshal(request.Sign(h.keysByNode[id])), "", "", 403)
	h.call(t, rosterApprovePath, cmd, "", origin, 401)
	h.call(t, rosterApprovePath, cmd, h.login, "https://else.invalid", 403)
	h.call(t, rosterApprovePath, `{"revision":1,"digest":"x","node":"unlisted"}`, h.login, origin, 400)
	h.call(t, rosterApprovePath, `{"revision":1,"digest":"x"}`, h.login, origin, 409)
	user := &h.g.sessions.state.Browsers[0]
	until := user.verifiedUntil
	user.verifiedUntil = time.Time{}
	h.call(t, rosterApprovePath, cmd, h.login, origin, 403)
	user.verifiedUntil = until
	for range 2 {
		h.call(t, rosterApprovePath, cmd, h.login, origin, 200)
	}
	if v := h.status(t); v.Mark != next.Mark() || v.Proposal != "approved" || len(v.Members) != 4 || len(h.g.roster.state.Changes) != 1 {
		t.Fatal("duplicate admission")
	}
	member := mesh.RosterCopy{Node: id, Incarnation: 1}
	lost := func(path string, in, out any) bool {
		if p, ok := in.(mesh.RosterPacket); ok && p.Report.Stored == next.Mark() {
			return false
		}
		return h.exchange(t)(path, in, out)
	}
	if member.Sync(h.pin, h.keysByNode[id], lost, save) == nil || member.Current == nil ||
		h.g.roster.state.Receipts[id].Report.At != 0 {
		t.Fatal("pull mistaken for receipt")
	}
	h.reload(t)
	body, err := os.ReadFile(filepath.Join(folder, id))
	var restarted mesh.RosterCopy
	if err != nil || mesh.DecodeRoster(body, &restarted) != nil || !restarted.Matches(h.pin, next.ReportKeys[id]) {
		t.Fatal("offline copy unavailable")
	}
	noSave := func(mesh.RosterCopy) error { t.Fatal("duplicate write"); return nil }
	if restarted.Sync(h.pin, h.keysByNode[id], h.exchange(t), noSave) != nil {
		t.Fatal("retry of receipt")
	}
	h.reload(t)
	if h.g.roster.state.Receipts[id].Report.Stored != next.Mark() {
		t.Fatal("missing receipt after gateway restart")
	}
	h.call(t, mesh.RosterEndpoint, marshal(oldProof), "", "", 403)
	final, cmd2 := h.stage(t, "also-new")
	h.call(t, rosterApprovePath, cmd2, h.login, origin, 200)
	h.call(t, rosterApprovePath, cmd, h.login, origin, 409)
	h.reload(t)
	if h.g.roster.state.Receipts["reader"].Report.Stored.Generation != 1 {
		t.Fatal("lost history")
	}
	if reader.Sync(h.pin, h.keysByNode["reader"], h.exchange(t), save) != nil || reader.Current.Roster.Mark() != final.Mark() {
		t.Fatal("returning reader did not catch up")
	}
	h.reload(t)
	v = h.status(t)
	if v.Mark != final.Mark() || len(v.Members) != 5 {
		t.Fatal("restored status")
	}
	for _, row := range v.Members {
		want := map[string]uint64{"reader": 3, id: 2}[row.Node]
		if row.SavedGeneration != want || (row.SavedAt == 0) != (want == 0) {
			t.Fatal("wrong generation", row)
		}
	}
	n := h.g.network
	if !n.topology.IsPilot() || n.topology.Member(id) || n.keys[id] != nil || n.current().Policy != mesh.Initial() || len(n.observations) != 0 {
		t.Fatal("comparison changed live v1 deployment")
	}
	h.call(t, mesh.Endpoint, marshal(h.packet("A", time.Now())), "", "", 200)
	t.Log("approved generations 1 -> 2 -> 3, reader resumed at 3, other device retained 2, v1 report accepted")
}

func TestRosterRejectsChangedProposalAndBadState(t *testing.T) {
	h := makeRosterLab(t)
	r, cmd := h.stage(t, "another")
	_, newCmd := h.stage(t, "changed")
	h.call(t, rosterApprovePath, cmd, h.login, origin, 409)
	r.Deployment.Contacts = [2]string{"another", "east"}
	storeRosterFixture(t, h.candidate, r.Sign(h.root))
	if h.status(t).Proposal != "invalid" {
		t.Fatal("contact change via enrollment")
	}
	h.call(t, rosterApprovePath, newCmd, h.login, origin, 409)
	_, cmd = h.stage(t, "another")
	state, _ := os.ReadFile(h.state)
	if err := os.WriteFile(h.state, []byte("{"), 0600); err != nil {
		t.Fatal(err)
	}
	h.call(t, rosterApprovePath, cmd, h.login, origin, 503)
	if h.status(t).Mark != h.initial.Mark() || loadRoster(h.trust, h.state, h.candidate) != nil {
		t.Fatal("damaged ledger was replaced")
	}
	if os.WriteFile(h.state, state, 0600) != nil {
		t.Fatal("restore fixture")
	}
	h.call(t, rosterApprovePath, cmd, h.login, origin, 200)
	st := h.g.roster.state
	st.Changes[0].Previous.Digest = "damaged"
	storeRosterFixture(t, h.state, st)
	if loadRoster(h.trust, h.state, h.candidate) != nil {
		t.Fatal("invalid history loaded")
	}
	h.g.roster = nil
	h.call(t, rosterStatusPath, "{}", h.login, origin, 503)
	h.call(t, statusPath, "{}", h.login, origin, 200)
}

func TestRosterWriteFailureAndParallelApproval(t *testing.T) {
	h := makeRosterLab(t)
	_, cmd := h.stage(t, "remote")
	x, ok := readNetInput([]byte(cmd), rosterApprovePath)
	if !ok {
		t.Fatal("command")
	}
	var group sync.WaitGroup
	for range 8 {
		group.Add(1)
		go func() {
			defer group.Done()
			if _, status := h.g.networkAction(x, h.login, rosterApprovePath); status != 200 {
				t.Error(status)
			}
		}()
	}
	group.Wait()
	h.reload(t)
	if len(h.g.roster.state.Changes) != 1 {
		t.Fatal("approval recorded more than once")
	}
	s := mesh.RosterCopy{Node: "remote", Incarnation: 1}
	err := s.Sync(h.pin, h.keysByNode["remote"], h.exchange(t), func(mesh.RosterCopy) error { return errors.New("no space") })
	if err == nil || s.Current != nil || len(h.g.roster.state.Receipts) != 0 {
		t.Fatal("failed device save was acknowledged")
	}
}

func TestRosterStandalone(t *testing.T) {
	h := makeRosterLab(t)
	h.g.network = nil // No v1 pilot or its hard-coded hostnames.
	r, cmd := h.stage(t, "portable")
	h.call(t, rosterApprovePath, cmd, h.login, origin, 200)
	h.call(t, statusPath, "{}", h.login, origin, 503)
	h.call(t, mesh.Challenge, "{}", "", "", 404)
	h.call(t, mesh.RosterChallenge, "{}", h.login, origin, 404)
	srv := httptest.NewUnstartedServer(h.g)
	srv.StartTLS()
	defer srv.Close()
	client := srv.Client()
	client.Timeout = 5 * time.Second
	send := func(path string, src, dst any) bool {
		req, err := http.NewRequest("POST", srv.URL+path, strings.NewReader(marshal(src)))
		if err != nil {
			t.Fatal(err)
		}
		req.Host = host
		req.Header.Set("Content-Type", "application/json")
		resp, err := client.Do(req)
		if err != nil {
			t.Fatal(err)
		}
		defer resp.Body.Close()
		body, err := io.ReadAll(io.LimitReader(resp.Body, mesh.RosterLimit+1))
		return err == nil && resp.StatusCode == 200 && mesh.DecodeRoster(body, dst) == nil
	}
	copy := mesh.RosterCopy{Node: "portable", Incarnation: 1}
	local := filepath.Join(t.TempDir(), "saved")
	err := copy.Sync(h.pin, h.keysByNode[copy.Node], send, func(next mesh.RosterCopy) error {
		return writePrivate(local, []byte(marshal(next)))
	})
	if err != nil || copy.Current.Roster.Mark() != r.Mark() {
		t.Fatal("standalone delivery", err)
	}
	srv.CloseClientConnections()
	h.reload(t)
	if h.g.roster.state.Receipts[copy.Node].Report.Stored != r.Mark() {
		t.Fatal("missing proof")
	}
}
