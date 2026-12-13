package main

import (
	"clusterpilot/web/mesh"
	"crypto/ed25519"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

func TestSignedExitPlan(t *testing.T) {
	h := makeNet(t)
	n := h.g.network
	now := time.Now()
	n.exitDir = t.TempDir()
	for _, node := range mesh.Pilot().Members() {
		addr := map[string]string{"A": "192.0.2.12:1234", "B": "192.0.2.13:443", "Mac": "192.0.2.13:1439", "C": "192.0.2.14:353"}[node]
		if _, ok := n.receiveFrom(h.packet(node, now), now, addr); !ok {
			t.Fatal("setup")
		}
	}
	cat := mesh.Catalog{
		Generation: 7, Domains: map[string]string{"B": "hk", "C": "tokyo", "Mac": "home", "A": "hub"},
		Items: []mesh.Resource{
			{ID: "hostname", Kind: "named", Owner: "B", Allowed: []string{}},
			{ID: "copies", Kind: "replica", Owner: "B", Revision: strings.Repeat("6", 64), Allowed: []string{"Mac"}},
			{ID: "flex", Kind: "service", Owner: "B", Revision: strings.Repeat("7", 64), Allowed: []string{"C", "A"}},
			{ID: "restricted", Kind: "service", Owner: "Mac", Revision: strings.Repeat("8", 64), Allowed: []string{"C"}},
		}}
	store := func(file string, data any) {
		if err := os.WriteFile(filepath.Join(n.exitDir, file+".json"), []byte(marshal(data)), 0600); err != nil {
			t.Fatal(err)
		}
	}
	if !cat.Valid() {
		t.Fatal("catalog")
	}
	store("catalog", cat)
	records := map[string]mesh.Inventory{}
	for _, node := range mesh.Pilot().Members() {
		inv := mesh.Inventory{Node: node, Catalog: cat.Fingerprint(), Observed: now.UnixMilli(), FreeSlots: 1, Accepted: []string{}, Unsettled: []string{}, Verified: map[string]string{}}
		for _, it := range cat.Items[1:] {
			inv.Verified[it.ID] = it.Revision
		}
		records[node] = inv
	}
	set := func(node string, x mesh.Inventory) {
		w, ok := x.Sign(node, h.keys[node], now)
		if !ok {
			t.Fatal("witness")
		}
		store(node, w)
	}
	for id, x := range records {
		set(id, x)
	}
	view := func() removal { return n.assess(n.view(now), "B", now) }
	first := view()
	if first.CanRemove || len(first.Resources) != 3 || first.Resources[0].Reason != "named_endpoint_lost" || first.Resources[1].Reason != "no_independent_copy" || first.Resources[2].Alternate != "C" {
		t.Fatalf("wrong exit %v", first)
	}
	if view().Evidence != first.Evidence || len(first.Evidence) != 64 || first.ValidUntil != now.Add(30*time.Second).UnixMilli() {
		t.Fatal("unstable result")
	}
	if !strings.Contains(marshal(first), "shared_egress") || strings.Contains(marshal(n.view(now)), "192.0.2.") {
		t.Fatal("shared egress")
	}
	now = now.Add(time.Second)
	if _, ok := n.receiveFrom(h.packet("Mac", now), now, "192.0.2.15:1439"); !ok {
		t.Fatal("refresh")
	}
	if independent := view(); independent.Resources[1].Reason != "copy_verified" || independent.Evidence == first.Evidence ||
		strings.Contains(marshal(independent), "shared_egress") {
		t.Fatal("independent placement not reassessed")
	}
	x := records["Mac"]
	x.Draining = true
	set("Mac", x)
	both := view()
	if both.Evidence == first.Evidence || both.Resources[1].Reason != "no_independent_copy" || both.Resources[2].Alternate != "A" || both.Resources[3].Alternate != "C" {
		t.Fatalf("joint assignment: %+v", both.Resources)
	}
	a := records["A"]
	a.FreeSlots = 0
	set("A", a)
	if !strings.Contains(marshal(view().Blockers), "capacity_exhausted") {
		t.Fatal("overbooked C")
	}
	x = records["B"]
	x.Accepted = []string{"job1"}
	x.Unsettled = []string{"job2"}
	set("B", x)
	if v := view(); len(v.Tasks) != 2 || v.Tasks[1].Task != "job2" || !strings.Contains(marshal(v.Blockers), "unsettled_result") {
		t.Fatal("in-flight jobs")
	}
	if v := n.assess(n.view(now.Add(mesh.Fresh)), "B", now.Add(mesh.Fresh)); len(v.Tasks) > 0 || !strings.Contains(marshal(v.Unknown), "inventory_confirmation") {
		t.Fatal("stale report")
	}
	cat.Generation++
	store("catalog", cat)
	if v := view(); len(v.Tasks) > 0 || v.Resources[1].Reason != "owner_unconfirmed" {
		t.Fatal("replayed old catalog")
	}
}

func TestSharedFailureGroups(t *testing.T) {
	cat := mesh.Catalog{Domains: map[string]string{"A": "hub", "B": "site", "Mac": "site", "C": "remote"}}
	original := cat.Fingerprint()
	merged := effectiveCatalog(cat, []sharedEgress{{"A", "B"}, {"C", "Mac"}})
	for node, domain := range merged.Domains {
		if domain != merged.Domains["A"] {
			t.Fatalf("group split at %s", node)
		}
	}
	if cat.Fingerprint() != original {
		t.Fatal("signed catalog changed")
	}
}

func TestInvalidWitnessAndIndependentCopy(t *testing.T) {
	now := time.Now()
	pub, priv, _ := ed25519.GenerateKey(nil)
	fingerprint := strings.Repeat("a", 64)
	v := mesh.Inventory{Node: "B", Catalog: fingerprint, Observed: now.UnixMilli(), FreeSlots: 2, Accepted: []string{}, Unsettled: []string{}, Verified: map[string]string{}}
	valid, ok := v.Sign("B", priv, now)
	if !ok || !valid.Verify("B", fingerprint, pub, now) {
		t.Fatal("signature")
	}
	if _, ok = v.Sign("Mac", priv, now); ok {
		t.Fatal("substituted reporter")
	}
	valid.Inventory.FreeSlots = 3
	if valid.Verify("B", fingerprint, pub, now) {
		t.Fatal("tamper accepted")
	}
	v.Accepted = []string{"a", "a"}
	if _, ok := v.Sign("B", priv, now); ok {
		t.Fatal("duplicate")
	}
	d := strings.Repeat("c", 64)
	cat := mesh.Catalog{Generation: 1, Domains: map[string]string{"B": "rack", "Mac": "rack", "C": "second", "A": "third"}, Items: []mesh.Resource{{ID: "asset", Revision: d, Kind: "replica", Owner: "B", Allowed: []string{"Mac"}}}}
	holders := map[string]mesh.Inventory{"Mac": {Verified: map[string]string{"asset": d}}, "B": {Verified: map[string]string{"asset": d}}, "C": {Verified: map[string]string{"asset": d}}}
	if !cat.Valid() || cat.Simulate("B", holders)[0].Reason != "no_independent_copy" {
		t.Fatal("shared failure domain or unauthorized substitute")
	}
	cat.Items[0].Allowed = []string{"C", "C"}
	if cat.Valid() {
		t.Fatal("duplicate destination")
	}
	cat.Items[0].Allowed = []string{"D"}
	if cat.Valid() {
		t.Fatal("foreign relay must not receive payloads")
	}
}
