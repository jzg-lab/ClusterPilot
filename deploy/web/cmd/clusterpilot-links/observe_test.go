package main

import (
	"clusterpilot/web/mesh"
	"crypto/ed25519"
	"encoding/json"
	"errors"
	"slices"
	"strings"
	"testing"
	"time"
)

func TestConverge(t *testing.T) {
	c := local{Node: "C", HongKong: "192.0.2.5", Turkey: "192.0.2.7"}
	endpoints := c.contacts()
	var added []string
	rows := []connector{}
	ok := 0
	put := func(url string) { var x connector; x.URL.URL = url; x.Status = &ok; rows = append(rows, x) }
	peers := []peer{{"", addresses["C"], "jp", "Local"}, {"", addresses["A"], "mgr", "relay(2)"}, {"", addresses["B"], "hk", "p2p"}, {"", "", "PublicServer_CP-D", "p2p"}}
	hops := []hop{{addresses["B"] + "/24", "hk", 1, "DIRECT", ""}, {"", "PublicServer_CP-D", 1, "DIRECT", ""}, {addresses["A"] + "/24", "mgr", 2, "", "PublicServer_CP-D"}}
	cli := func(dst any, args ...string) bool {
		switch args[0] {
		case "peer":
			*dst.(*[]peer) = peers
		case "route":
			*dst.(*[]hop) = hops
		case "connector":
			switch args[1] {
			case "list":
				*dst.(*[]connector) = rows
			case "add":
				added = append(added, args[2])
				put(args[2])
			default:
				t.Fatal("unexpected mutation")
			}
		default:
			t.Fatal("unknown command")
		}
		return true
	}
	run := func(p mesh.Policy, repair bool) mesh.Report {
		return observe(c.Node, p, endpoints, addresses, cli, repair)
	}
	want := mesh.Policy{Revision: 2, Primary: "D", Standby: "B"}
	if run(want, false).Links["B"] != "missing" || len(added) > 0 {
		t.Fatal("inspect mutates")
	}
	r := run(want, true)
	peers = append(peers, peer{"", "", "PublicServer_CP-D", "relay(3)"})
	if x := run(want, true); x.Links["D"] != "up" || x.Paths["B"] != "direct" {
		t.Fatal("remote relay label hid local peers")
	}
	peers = append(peers, peer{"", "", "PublicServer_CP-D", "p2p"})
	if x := run(want, true); x.Links["D"] != "unknown" || x.Paths["A"] != "unknown" ||
		x.Links["B"] != "up" || x.Paths["B"] != "direct" {
		t.Fatal("ambiguous direct relay")
	}
	peers = peers[:len(peers)-1]
	hops = append(hops, hops[2])
	if x := run(want, false); x.Paths["A"] != "unknown" || x.Paths["B"] != "direct" {
		t.Error("one duplicate route hid an unrelated direct path")
	}
	hops = hops[:len(hops)-1]
	peers = append(peers, peers[1])
	if x := run(want, false); x.Paths["A"] != "unknown" || x.Paths["B"] != "direct" || x.Links["D"] != "up" {
		t.Error("one conflicting member hid other peers")
	}
	peers = peers[:len(peers)-1]
	put(endpoints["D"])
	if x := run(want, true); x.Links["D"] != "unknown" || x.Paths["A"] != "unknown" || x.Paths["B"] != "direct" || len(added) != 2 {
		t.Error("duplicate connector should only affect its own contact")
	}
	rows = rows[:len(rows)-1]
	if !slices.Equal(added, []string{endpoints["D"], endpoints["B"]}) || r.Paths["A"] != "D" || r.Paths["B"] != "direct" || r.Paths["Mac"] != "absent" {
		t.Fatal("repair and routes", r)
	}
	hops[2].NextName = "hk"
	if r = run(want, true); r.Paths["A"] != "unknown" || len(added) != 2 {
		t.Fatal("conflict/preserved links")
	}
	hops[2].Next = addresses["B"] + "/24"
	if run(want, true).Paths["A"] != "B" {
		t.Fatal("B route")
	}
	rows = nil
	put("unapproved")
	if r = run(want, true); r.Links["D"] != "unknown" || len(added) != 2 {
		t.Fatal("unknown connector touched")
	}
	rows = []connector{}
	peers[0].Cost = "p2p"
	if r = run(want, true); r.Links["B"] != "unknown" || len(added) != 2 {
		t.Fatal("wrong local node")
	}
	peers[0].Cost = "Local"
	run(mesh.Initial(), true)
	if !slices.Equal(added[2:], []string{endpoints["B"], endpoints["D"]}) {
		t.Fatal("default order")
	}
}
func TestLocalDecisionSurvivesDisconnect(t *testing.T) {
	_, key, _ := ed25519.GenerateKey(nil)
	current := mesh.Policy{Revision: 2, Primary: "D", Standby: "B"}
	report := mesh.Report{Node: "A", At: time.Now().UnixMilli(), Policy: current}
	var saved mesh.Policy
	send := func(next mesh.Policy) send {
		return func(path string, src, dst any) bool {
			if path == mesh.Challenge {
				*dst.(*string) = strings.Repeat("a", 24)
				return true
			}
			if path != mesh.Endpoint || src.(mesh.Packet).Report.Boot == "" {
				t.Fatal("challenge not bound")
			}
			*dst.(*mesh.Policy) = next
			return true
		}
	}
	for _, next := range []mesh.Policy{mesh.Initial(), {Revision: 2, Primary: "B", Standby: "D"}, {Revision: 3, Primary: "D", Standby: "A"}} {
		if v, ok := syncOrder(report, key, send(next), func(p mesh.Policy) error { t.Error("downgrade"); return nil }); ok || v != current {
			t.Fatal("order changed")
		}
	}
	next := mesh.Policy{Revision: 3, Primary: "B", Standby: "D"}
	if v, ok := syncOrder(report, key, send(next), func(p mesh.Policy) error { return errors.New("full") }); ok || v != current {
		t.Fatal("uncommitted")
	}
	if v, ok := syncOrder(report, key, func(string, any, any) bool { return false }, nil); ok || v != current {
		t.Fatal("A offline")
	}
	if v, ok := syncOrder(report, key, send(next), func(p mesh.Policy) error { saved = p; return nil }); !ok || v != next || saved != next {
		t.Fatal("commit")
	}
}

func TestSignedRosterProof(t *testing.T) {
	public, key, _ := ed25519.GenerateKey(nil)
	now := time.Now()
	r := mesh.Report{Node: "B", At: now.UnixMilli(), Boot: strings.Repeat("x", 24), Policy: mesh.Initial(),
		Links: map[string]string{"B": "self", "D": "up"}, Paths: map[string]string{"A": "direct", "C": "direct", "Mac": "unknown"}, Admission: strings.Repeat("b", 64)}
	raw, _ := json.Marshal(r.Sign(key))
	if hash, at, err := verifyAdmission(raw, public, now); err != nil || hash != r.Admission || at != now.Unix() {
		t.Fatal("valid snapshot")
	}
	if _, _, err := verifyAdmission(raw, public, now.Add(time.Minute)); err == nil {
		t.Fatal("stale proof")
	}
	for _, bad := range []string{"", "raw", strings.Repeat("A", 64)} {
		r.Admission = bad
		raw, _ = json.Marshal(r.Sign(key))
		if _, _, err := verifyAdmission(raw, public, now); err == nil {
			t.Fatal("bad commitment")
		}
	}
	r.Admission = "unconfirmed"
	raw, _ = json.Marshal(r.Sign(key))
	if hash, _, err := verifyAdmission(raw, public, now); err != nil || hash != "unconfirmed" {
		t.Fatal("withdrawal signal")
	}
}

func TestObservationUsesRegisteredRoles(t *testing.T) {
	topology, err := mesh.NewTopology(mesh.Deployment{
		Generation: 9, Controller: "hub", AdmissionSource: "node31", PublisherRelay: "node14",
		Contacts: [2]string{"node14", "node31"},
		Hosts: map[string]mesh.Host{
			"hub": {Incarnation: 1, Kind: "member"}, "node31": {Incarnation: 2, Kind: "member"},
			"node14": {Incarnation: 1, Kind: "relay"}, "node7": {Incarnation: 1, Kind: "member"},
		},
	})
	if err != nil {
		t.Fatal(err)
	}
	ips := map[string]string{"hub": "10.40.0.41", "node7": "10.40.0.32", "node31": "10.40.0.8"}
	inv := inventory{topology, ips, map[string]string{"node14": "external-14"}}
	contacts := map[string]string{"node14": "local-relay", "node31": "local-contact"}
	var connections []connector
	for _, address := range contacts {
		var c connector
		c.URL.URL = address
		c.Status = new(int)
		connections = append(connections, c)
	}
	next, name := "", "external-14"
	fake := func(dst any, args ...string) bool {
		switch args[0] {
		case "connector":
			if args[1] != "list" {
				t.Fatal("unexpected connection change")
			}
			*dst.(*[]connector) = connections
		case "peer":
			*dst.(*[]peer) = []peer{
				{"", ips["node7"], "client", "Local"}, {"", ips["node31"], "gateway", "p2p"},
				{"", ips["hub"], "owner", "relay(2)"}, {"", "", "external-14", "p2p"},
			}
		case "route":
			*dst.(*[]hop) = []hop{{ips["hub"], "owner", 2, next, name}, {ips["node31"], "gateway", 1, "DIRECT", ""}}
		default:
			t.Fatal("unexpected request")
		}
		return true
	}
	observeNow := func() mesh.Report {
		r, _ := inv.observe("node7", topology.Initial(), contacts, fake, false, false)
		return r
	}
	if v := observeNow(); v.Paths["hub"] != "node14" || v.Paths["node31"] != "direct" || len(v.Paths) != 2 {
		t.Fatal("relay path", v)
	}
	next, name = ips["node31"], "gateway"
	if observeNow().Paths["hub"] != "node31" {
		t.Fatal("member relay not observed")
	}
	next = ""
	if observeNow().Paths["hub"] != "unknown" {
		t.Fatal("ambiguous next hop")
	}
	ips["node31"] = ips["hub"]
	if v := observeNow(); v.Links["node14"] != "unknown" || v.Paths["hub"] != "unknown" {
		t.Fatal("duplicate address accepted")
	}
}

func TestPeerAddressPrefixNormalization(t *testing.T) {
	inv := inventory{topology: mesh.Pilot(), ips: addresses, relayNames: map[string]string{"D": "PublicServer_CP-D"}}
	var rows []peer
	cli := func(dst any, args ...string) bool {
		if args[0] != "peer" {
			t.Fatal("unexpected RPC")
		}
		rows = []peer{{IP: addresses["C"] + "/24", Name: "jp", Cost: "Local", ID: "2001"},
			{IP: addresses["B"] + "/24", Name: "hk", Cost: "p2p", ID: "2002"}}
		*dst.(*[]peer) = rows
		return true
	}
	got, ok := inv.peers(cli, "C")
	if !ok || got["C"].ID != "2001" || got["B"].Cost != "p2p" {
		t.Fatalf("prefixed EasyTier peers not matched: %+v", got)
	}
	if sameOverlayAddress("::ffff:10.0.0.1/128", addresses["C"]) || sameOverlayAddress("10.0.0.1/24", addresses["C"]) {
		t.Fatal("unexpected overlay address accepted")
	}
}
