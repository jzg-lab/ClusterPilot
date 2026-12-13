package mesh

import (
	"crypto/ed25519"
	"encoding/json"
	"slices"
	"strings"
	"testing"
	"time"
)

func deploymentFixture() Deployment {
	return Deployment{
		Generation: 12, Controller: "owner", AdmissionSource: "publish", PublisherRelay: "east",
		Contacts: [2]string{"west", "east"},
		Hosts: map[string]Host{
			"owner": {1, "member", "office"}, "west": {2, "member", "site1"},
			"east": {1, "relay", "site2"}, "publish": {1, "member", "home"},
			"reader": {6, "member", "work"}, "compute": {4, "member", "other"},
			"former": {2, "retired", "site3"},
		},
	}
}

func checked(t *testing.T, d Deployment) Topology {
	t.Helper()
	view, err := NewTopology(d)
	if err != nil {
		t.Fatal(err)
	}
	return view
}

func TestTopologyProgression(t *testing.T) {
	d := deploymentFixture()
	original := checked(t, d)
	if !original.MayFollow(checked(t, d)) || original.Binding() == "" {
		t.Fatal("repeat of the same approved generation")
	}
	d.Hosts["extra"] = Host{1, "member", "site4"}
	original.Members()[0] = "changed"
	if original.Member("extra") || !slices.Equal(original.Members(), []string{"compute", "owner", "publish", "reader", "west"}) ||
		checked(t, d).MayFollow(original) {
		t.Fatal("snapshot changed or accepted a conflicting generation")
	}
	d.Generation++
	enlarged := checked(t, d)
	if !enlarged.MayFollow(original) || original.MayFollow(enlarged) {
		t.Fatal("join/rollback")
	}
	d.Generation++
	d.Contacts[0] = "extra"
	d.Hosts["west"] = Host{2, "retired", "site1"}
	replaced := checked(t, d)
	if !replaced.MayFollow(enlarged) || replaced.Member("west") || replaced.Alternate("extra") != "east" ||
		replaced.Allows(enlarged.Initial()) || replaced.Allows(Pilot().Initial()) {
		t.Fatal("contact replacement")
	}
	d.Generation++
	delete(d.Hosts, "west")
	if checked(t, d).MayFollow(replaced) {
		t.Fatal("lost an identity retirement")
	}
	for _, epoch := range []uint64{1, 2, 3} {
		d.Hosts["west"] = Host{epoch, "member", "site1"}
		rejoin := checked(t, d)
		if rejoin.MayFollow(replaced) != (epoch == 3) || rejoin.Alternate("west") != "" {
			t.Fatalf("incorrect returning member at epoch %d", epoch)
		}
	}
}

func TestInvalidTopology(t *testing.T) {
	for _, change := range []func(*Deployment){
		func(d *Deployment) { d.Generation = 0 },
		func(d *Deployment) { d.Generation = MaxRevision + 1 },
		func(d *Deployment) { d.Controller = "former" },
		func(d *Deployment) { d.AdmissionSource = "east" },
		func(d *Deployment) { d.PublisherRelay = "compute" },
		func(d *Deployment) { d.Contacts[0] = "missing" },
		func(d *Deployment) { d.Contacts[0] = "former" },
		func(d *Deployment) { d.Contacts[0] = d.Contacts[1] },
		func(d *Deployment) { d.Hosts["unknown"] = d.Hosts["compute"] },
		func(d *Deployment) { d.Hosts["Reader"] = d.Hosts["reader"] },
		func(d *Deployment) { d.Hosts["../name"] = d.Hosts["compute"] },
		func(d *Deployment) { d.Hosts["physical-east"] = d.Hosts["compute"] },
		func(d *Deployment) { d.Hosts["extra"] = Host{1, "unrecognised", "home"} },
		func(d *Deployment) { d.Hosts["extra"] = Host{0, "member", "home"} },
	} {
		d := deploymentFixture()
		change(&d)
		if _, err := NewTopology(d); err == nil {
			t.Fatal("accepted invalid deployment", d)
		}
	}
}

func TestTopologyReportAndInventoryBindings(t *testing.T) {
	d := deploymentFixture()
	view := checked(t, d)
	now := time.Now()
	public, private, _ := ed25519.GenerateKey(nil)
	r := Report{Node: "reader", Boot: strings.Repeat("r", 24), At: now.UnixMilli(), Policy: view.Initial(),
		Links: map[string]string{"west": "up", "east": "up"}, Paths: map[string]string{
			"compute": "east", "west": "direct", "owner": "absent", "publish": "unknown",
		}}
	valid := func() bool { return view.Verify(r.Sign(private), r.Boot, public, now) }
	p := r.Sign(private)
	if !valid() || p.Valid(r.Boot, public, now) {
		t.Fatal("wrong scope")
	}
	r.Admission = "unconfirmed"
	if valid() {
		t.Fatal("reporter took on admission role")
	}
	r.Admission = ""
	for _, id := range []string{"compute", "former", "reader", "B", ""} {
		r.Paths["compute"] = id
		if valid() {
			t.Fatal("invalid path", id)
		}
	}
	r.Paths["compute"] = "east"
	r.Links["east"] = "down"
	if valid() {
		t.Fatal("relay link down")
	}
	r.Links["east"] = "up"
	cat := Catalog{Topology: view.Binding(), Generation: 3, Domains: map[string]string{}, Items: []Resource{
		{ID: "document", Owner: "compute", Kind: "replica", Revision: strings.Repeat("b", 64), Allowed: []string{"reader"}},
	}}
	for _, id := range view.Members() {
		cat.Domains[id] = view.Domain(id)
	}
	if !cat.ValidFor(view) || cat.Valid() {
		t.Fatal("catalog binding")
	}
	cat.Domains["compute"] = "unapproved"
	if cat.ValidFor(view) {
		t.Fatal("catalog changed a declared failure domain")
	}
	cat.Domains["compute"] = view.Domain("compute")
	inv := Inventory{Node: "reader", Catalog: cat.Fingerprint(), Observed: now.UnixMilli(),
		Accepted: []string{}, Unsettled: []string{}, Verified: map[string]string{}}
	w, ok := inv.SignFor(view, "reader", private, now)
	if !ok || !w.VerifyFor(view, "reader", cat.Fingerprint(), public, now) {
		t.Fatal("inventory")
	}
	d.Generation++
	d.Hosts["reader"] = Host{7, "member", "work"}
	next := checked(t, d)
	if !next.MayFollow(view) || next.Verify(p, r.Boot, public, now) || cat.ValidFor(next) {
		t.Fatal("old evidence survived a reinstall")
	}
	cat.Topology = next.Binding()
	if !cat.ValidFor(next) || w.VerifyFor(next, "reader", cat.Fingerprint(), public, now) {
		t.Fatal("old inventory under new deployment")
	}
}

func TestPilotBytesUnchanged(t *testing.T) {
	b, _ := json.Marshal(Initial())
	if string(b) != `{"revision":1,"primary":"B","standby":"D"}` || !slices.Equal(Pilot().Members(), []string{"A", "B", "C", "Mac"}) {
		t.Fatal("v1 wire contract changed")
	}
}
