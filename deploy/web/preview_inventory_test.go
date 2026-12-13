package main

import (
	"clusterpilot/web/mesh"
	"crypto/ed25519"
	"encoding/json"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

// The isolated integration test supplies signed records from two local Rust
// workers and the two public verification keys. It uses no live credentials.
func TestLivePreviewWitness(t *testing.T) {
	path := os.Getenv("CP_TEST_PREVIEW_WITNESS")
	if path == "" {
		t.Skip("run tests/preview_inventory.py with the preview-jobs feature")
	}
	raw, err := os.ReadFile(path)
	var fixture struct {
		Keys    map[string]ed25519.PublicKey
		Catalog mesh.Catalog
		Trials  map[string]map[string]mesh.Witness
		Task    string
	}
	if err != nil || json.Unmarshal(raw, &fixture) != nil || !fixture.Catalog.Valid() || len(fixture.Keys) != 2 ||
		len(fixture.Trials) != 6 || fixture.Task == "" {
		t.Fatal("incomplete fixture")
	}
	n := makeNet(t).g.network
	n.keys = fixture.Keys
	n.exitDir = t.TempDir()
	save := func(name string, v any) {
		if err := os.WriteFile(filepath.Join(n.exitDir, name+".json"), []byte(marshal(v)), 0600); err != nil {
			t.Fatal(err)
		}
	}
	save("catalog", fixture.Catalog)
	s := snapshot{topology: n.topology, Policy: mesh.Initial(), Nodes: []nodeStatus{{Node: "B", State: "applied"}, {Node: "C", State: "applied"}}}
	var previous string
	for _, tc := range []struct{ label, service, replica, task, blocker string }{
		{"initial", "replacement_candidate", "no_independent_copy", "", ""},
		{"draining", "replacement_candidate", "no_independent_copy", "accepted", "in_flight"},
		{"busy", "capacity_exhausted", "no_independent_copy", "accepted", "in_flight"},
		{"archived", "replacement_candidate", "copy_verified", "accepted", "in_flight"},
		{"unsettled", "replacement_candidate", "copy_verified", "unsettled", "unsettled_result"},
		{"revoked", "no_approved_provider", "copy_verified", "unsettled", "unsettled_result"},
	} {
		now := time.Now()
		for _, id := range []string{"C", "B"} {
			item := fixture.Trials[tc.label][id]
			if !item.Verify(id, fixture.Catalog.Fingerprint(), n.keys[id], now) {
				t.Fatal(tc.label, id, "invalid evidence")
			}
			save(id, item)
		}
		v := n.assess(s, "C", now)
		if v.CanRemove || v.Evidence == previous || len(v.Resources) != 2 || v.Resources[0].Reason != tc.service ||
			v.Resources[1].Reason != tc.replica || v.ValidUntil > now.Add(30*time.Second).UnixMilli() {
			t.Fatalf("%s: bad preview %+v", tc.label, v)
		}
		if tc.task != "" && (len(v.Tasks) != 1 || v.Tasks[0] != (taskImpact{"C", fixture.Task, tc.task}) ||
			!strings.Contains(marshal(v.Blockers), tc.blocker)) {
			t.Fatal(tc.label, "missing task blocker")
		}
		previous = v.Evidence
		stale := n.assess(s, "C", now.Add(mesh.Fresh))
		if len(stale.Tasks) != 0 || stale.Resources[0].Reason != "owner_unconfirmed" || stale.Evidence == previous {
			t.Fatal(tc.label, "stale observation reused")
		}
	}
}

func TestLivePairedWitness(t *testing.T) {
	path := os.Getenv("CP_TEST_PREVIEW_WITNESS")
	if path == "" {
		t.Skip("run tests/preview_inventory.py")
	}
	raw, err := os.ReadFile(path)
	var input struct {
		Keys            map[string]ed25519.PublicKey
		Catalog         mesh.Catalog
		Pending, Active map[string]mesh.Witness
	}
	if err != nil || json.Unmarshal(raw, &input) != nil || !input.Catalog.Valid() {
		t.Fatal("fixture")
	}
	n := makeNet(t).g.network
	n.exitDir = t.TempDir()
	n.keys = input.Keys
	put := func(name string, item any) {
		if os.WriteFile(filepath.Join(n.exitDir, name+".json"), []byte(marshal(item)), 0600) != nil {
			t.Fatal("write")
		}
	}
	put("catalog", input.Catalog)
	s := snapshot{topology: n.topology, Policy: mesh.Initial(), Nodes: []nodeStatus{{Node: "B", State: "applied"}, {Node: "C", State: "applied"}}}
	now := time.Now()
	review := func(records map[string]mesh.Witness, confirmed bool) removal {
		for node, w := range records {
			if !w.Verify(node, input.Catalog.Fingerprint(), n.keys[node], now) {
				t.Fatal("incomplete signed inventory")
			}
			put(node, w)
		}
		got := n.assess(s, "C", now)
		if got.CanRemove || len(got.Executors) != 2 || len(got.Resources) != 2 ||
			(got.Resources[0].Reason == "handoff_confirmed") != confirmed ||
			got.Resources[1].Reason == "handoff_confirmed" {
			t.Fatalf("unexpected decision %+v", got)
		}
		return got
	}
	before := review(input.Pending, false)
	after := review(input.Active, true)
	if before.Evidence == after.Evidence || after.Executors[0].Stage != "active" || after.Executors[1].Stage != "retired" ||
		after.Executors[0].Change != after.Executors[1].Change {
		t.Fatal("missing transition")
	}
	s.SharedEgress = []sharedEgress{{"B", "C"}}
	review(input.Active, false)
	s.SharedEgress = nil
	if err := os.Remove(filepath.Join(n.exitDir, "B.json")); err != nil {
		t.Fatal(err)
	}
	if n.assess(s, "C", now).Resources[0].Reason == "handoff_confirmed" {
		t.Fatal("inferred from one side")
	}
}
