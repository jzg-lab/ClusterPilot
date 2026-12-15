package main

import (
	"bytes"
	"crypto/ed25519"
	"encoding/json"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"testing"
	"time"

	"clusterpilot/web/mesh"
)

type observationLab struct {
	roster  mesh.Roster
	pin     mesh.RosterPin
	copy    mesh.RosterCopy
	config  observationConfig
	signing ed25519.PrivateKey
	keys    map[string]ed25519.PrivateKey
	peerIDs map[string]string
	routes  []hop
}

func newObservationLab(t *testing.T) observationLab {
	t.Helper()
	rootPub, rootKey, _ := ed25519.GenerateKey(nil)
	r := mesh.Roster{Network: "isolated", Deployment: mesh.Deployment{
		Generation: 4, Controller: "owner", Contacts: [2]string{"front", "relay"},
		AdmissionSource: "front", PublisherRelay: "relay",
		Hosts: map[string]mesh.Host{
			"owner": {Kind: "member", Incarnation: 1, Domain: "lab"},
			"front": {Kind: "member", Incarnation: 2, Domain: "a"},
			"relay": {Kind: "relay", Incarnation: 3, Domain: "b"},
			"left":  {Kind: "member", Incarnation: 7, Domain: "left"},
			"right": {Kind: "member", Incarnation: 9, Domain: "right"},
		}}, ReportKeys: map[string]ed25519.PublicKey{}}
	keys := map[string]ed25519.PrivateKey{}
	for _, id := range []string{"owner", "front", "left", "right"} {
		pub, key, _ := ed25519.GenerateKey(nil)
		r.ReportKeys[id] = pub
		keys[id] = key
	}
	pin := mesh.RosterPin{Network: r.Network, Controller: "owner", Authority: rootPub}
	signed := r.Sign(rootKey)
	c := mesh.RosterCopy{Node: "left", Incarnation: 7, Current: &signed}
	addrs := map[string]string{"owner": "10.33.0.1", "front": "10.33.0.2", "left": "10.33.0.4", "right": "10.33.0.5"}
	names := map[string]string{"relay": "PublicServer_relay"}
	contacts := map[string]string{"front": "tcp://127.0.0.1:22001", "relay": "tcp://127.0.0.1:22002"}
	lab := observationLab{roster: r, pin: pin, copy: c, signing: keys["left"], keys: keys,
		config:  observationConfig{Roster: r.Mark(), Instance: "instance-left", Portal: 22000, Addresses: addrs, RelayNames: names, Contacts: contacts},
		peerIDs: map[string]string{"left": "2001", "front": "2002", "right": "2003"},
		routes: []hop{{IP: addrs["left"] + "/24", Name: "left", Hops: 0, Next: "-", NextName: "Local"},
			{IP: addrs["front"] + "/24", Name: "front", Hops: 1, Next: "DIRECT", NextName: "DIRECT"},
			{IP: addrs["right"] + "/24", Name: "right", Hops: 1, Next: "DIRECT", NextName: "DIRECT"}}}
	return lab
}

func (l observationLab) cli(t *testing.T, mutate func([]string) runtimeNode) rpc {
	t.Helper()
	nodeCalls := 0
	return func(dst any, args ...string) bool {
		switch args[0] {
		case "node":
			nodeCalls++
			n := runtimeNode{Instance: l.config.Instance, Address: l.config.Addresses["left"] + "/24", PeerID: 2001}
			if mutate != nil {
				n = mutate(args)
			}
			*dst.(*runtimeNode) = n
		case "peer":
			*dst.(*[]peer) = []peer{{ID: l.peerIDs["left"], IP: l.config.Addresses["left"], Name: "left", Cost: "Local"},
				{ID: l.peerIDs["front"], IP: l.config.Addresses["front"], Name: "front", Cost: "p2p"},
				{ID: l.peerIDs["right"], IP: l.config.Addresses["right"], Name: "right", Cost: "p2p"}}
		case "connector":
			if args[1] != "list" {
				t.Error("observation mutated connector")
				return false
			}
			rows := []connector{}
			for _, v := range l.config.Contacts {
				var c connector
				c.URL.URL = v
				c.Status = new(int)
				rows = append(rows, c)
			}
			*dst.(*[]connector) = rows
		case "route":
			*dst.(*[]hop) = l.routes
		default:
			t.Errorf("unexpected local RPC %v", args)
			return false
		}
		return true
	}
}

func TestRosterPathObservationAndFailures(t *testing.T) {
	l := newObservationLab(t)
	p, err := l.config.sample(l.copy, "right", l.cli(t, nil))
	if err != nil || p.Via != "direct" || p.Binding == "" || p.Incarnation != 7 || p.Roster != l.roster.Mark() {
		t.Fatalf("sample %+v %v", p, err)
	}
	if got := p.compare(l.roster, func() observedPath {
		q := p
		q.From, q.To = p.To, p.From
		q.Incarnation = l.roster.Deployment.Hosts[q.From].Incarnation
		return observedPath{q, ed25519.Sign(l.keys["right"], q.message())}
	}(), time.Now()); got != "direct" {
		t.Fatal(got)
	}
	for _, change := range []func(*pathObservation){
		func(q *pathObservation) { q.Roster.Generation-- },
		func(q *pathObservation) { q.Incarnation-- },
		func(q *pathObservation) { q.At = time.Now().Add(-time.Minute).UnixMilli() },
		func(q *pathObservation) { q.Via = "unknown" },
		func(q *pathObservation) { q.Binding = "bad" },
		func(q *pathObservation) { q.From = "front" },
		func(q *pathObservation) { q.To = "owner" },
	} {
		q := p
		change(&q)
		remote := q
		remote.From, remote.To = p.To, p.From
		remote.Incarnation = l.roster.Deployment.Hosts[remote.From].Incarnation
		proof := observedPath{remote, ed25519.Sign(l.keys["right"], remote.message())}
		if got := q.compare(l.roster, proof, time.Now()); got != "unknown" {
			t.Fatalf("accepted changed proof %+v", q)
		}
	}
	far := p
	far.From, far.To = p.To, p.From
	far.Incarnation = l.roster.Deployment.Hosts[far.From].Incarnation
	far.At = p.At - int64(6*time.Second/time.Millisecond)
	if p.compare(l.roster, observedPath{far, ed25519.Sign(l.keys["right"], far.message())}, time.Now()) != "unknown" {
		t.Fatal("distant reciprocal samples accepted")
	}
	remoteBad := p
	remoteBad.From, remoteBad.To = p.To, p.From
	remoteBad.Incarnation = l.roster.Deployment.Hosts[remoteBad.From].Incarnation
	badSignature := observedPath{remoteBad, bytes.Repeat([]byte{1}, ed25519.SignatureSize)}
	if p.compare(l.roster, badSignature, time.Now()) != "unknown" {
		t.Fatal("bad signature")
	}
	remote := p
	remote.From, remote.To = p.To, p.From
	remote.Incarnation = l.roster.Deployment.Hosts[remote.From].Incarnation
	remote.At = time.Now().Add(-time.Minute).UnixMilli()
	stale := observedPath{remote, ed25519.Sign(l.keys["right"], remote.message())}
	if p.compare(l.roster, stale, time.Now().Add(time.Minute)) != "unknown" {
		t.Fatal("stale reciprocal evidence")
	}
	for _, id := range []string{"absent", "unknown"} {
		q := p
		q.Via = id
		q.Binding = ""
		remote := q
		remote.From, remote.To = p.To, p.From
		remote.Incarnation = l.roster.Deployment.Hosts[remote.From].Incarnation
		if q.compare(l.roster, observedPath{remote, ed25519.Sign(l.keys["right"], remote.message())}, time.Now()) != id {
			t.Fatal("absence not preserved")
		}
	}
	bad := l
	bad.config.Roster.Generation--
	if _, err := bad.config.sample(bad.copy, "right", bad.cli(t, nil)); err == nil {
		t.Fatal("stale config accepted")
	}
	bad = l
	bad.config.Instance = "old-instance"
	if _, err := bad.config.sample(bad.copy, "right", bad.cli(t, func(_ []string) runtimeNode {
		return runtimeNode{Instance: "instance-left", Address: bad.config.Addresses["left"] + "/24", PeerID: 2001}
	})); err == nil {
		t.Fatal("old instance accepted")
	}
	bad = l
	bad.config.Addresses["left"] = bad.config.Addresses["right"]
	if _, err := bad.config.sample(bad.copy, "right", bad.cli(t, nil)); err == nil {
		t.Fatal("duplicate address accepted")
	}
	bad = l
	bad.config.Contacts["stranger"] = "tcp://127.0.0.1:22003"
	if _, err := bad.config.sample(bad.copy, "right", bad.cli(t, nil)); err == nil {
		t.Fatal("unapproved endpoint accepted")
	}
	bad = l
	bad.config.Contacts["front"] = "tcp://example.com:22001"
	if _, err := bad.config.sample(bad.copy, "right", bad.cli(t, nil)); err == nil {
		t.Fatal("DNS contact accepted")
	}
	bad = l
	calls := 0
	restarting := bad.cli(t, func(_ []string) runtimeNode {
		calls++
		n := runtimeNode{Instance: bad.config.Instance, Address: bad.config.Addresses["left"] + "/24", PeerID: 2001}
		if calls == 2 {
			n.Instance = "same-address-new-instance"
		}
		return n
	})
	if _, err := bad.config.sample(bad.copy, "right", restarting); err == nil {
		t.Fatal("restart during observation accepted")
	}
	bad = l
	bad.peerIDs["left"] = "2002"
	if _, err := bad.config.sample(bad.copy, "right", bad.cli(t, nil)); err == nil {
		t.Fatal("local peer id mismatch")
	}
}

func TestRosterInspectDoesNotLeakOrAlterState(t *testing.T) {
	l := newObservationLab(t)
	dir := t.TempDir()
	t.Chdir(dir)
	trust, _ := json.Marshal(l.pin)
	seed := l.signing.Seed()
	for name, data := range map[string][]byte{"roster-pin.json": trust, "report.seed": seed} {
		if err := os.WriteFile(name, data, 0600); err != nil {
			t.Fatal(err)
		}
	}
	raw, _ := json.Marshal(l.copy)
	if err := os.WriteFile("roster-local.json", raw, 0600); err != nil {
		t.Fatal(err)
	}
	config, _ := json.Marshal(l.config)
	if err := os.WriteFile("roster-observer.json", config, 0600); err != nil {
		t.Fatal(err)
	}
	before, _ := os.ReadFile("roster-local.json")
	var out bytes.Buffer
	cliCalls := 0
	fake := l.cli(t, nil)
	wrapped := rpc(func(dst any, args ...string) bool { cliCalls++; return fake(dst, args...) })
	if err := inspectRoster(l.copy, l.signing, "/tmp/easytier-cli", "right", false, nil, &out, wrapped); err != nil {
		t.Fatal(err)
	}
	after, _ := os.ReadFile("roster-local.json")
	if !bytes.Equal(before, after) || cliCalls == 0 {
		t.Fatal("state changed or local sample missing")
	}
	for _, secret := range [][]byte{[]byte("tcp://"), []byte("127.0.0.1"), []byte("instance-left"), seed, l.pin.Authority} {
		if bytes.Contains(out.Bytes(), secret) {
			t.Fatalf("private value in report: %s", secret)
		}
	}
	var got observedPath
	if err := json.Unmarshal(out.Bytes(), &got); err != nil || got.Observation.Via != "direct" {
		t.Fatal("invalid redacted report", err)
	}
	if filepath.Base("roster-local.json") != "roster-local.json" || strconv.Itoa(int(l.config.Portal)) != "22000" {
		t.Fatal("fixture")
	}
	if err := os.Chmod("roster-observer.json", 0644); err != nil {
		t.Fatal(err)
	}
	out.Reset()
	if inspectRoster(l.copy, l.signing, "/tmp/easytier-cli", "right", false, nil, &out, wrapped) == nil || out.Len() != 0 {
		t.Fatal("unprivate observation config accepted")
	}
	if strings.Contains(out.String(), "tcp://") {
		t.Fatal("connector leaked")
	}
}
