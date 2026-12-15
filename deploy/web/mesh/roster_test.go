package mesh

import (
	"crypto/ed25519"
	"encoding/json"
	"fmt"
	"maps"
	"strings"
	"testing"
	"time"
)

func rosterFixture(t *testing.T) (Roster, RosterPin, ed25519.PrivateKey, ed25519.PrivateKey) {
	t.Helper()
	d := deploymentFixture()
	d.Generation = 1
	r := Roster{"zone", d, map[string]ed25519.PublicKey{}}
	var reader ed25519.PrivateKey
	for _, id := range checked(t, d).Members() {
		pub, key, _ := ed25519.GenerateKey(nil)
		r.ReportKeys[id] = pub
		if id == "reader" {
			reader = key
		}
	}
	pub, root, _ := ed25519.GenerateKey(nil)
	return r, RosterPin{"zone", d.Controller, pub}, root, reader
}

func TestRosterPinnedAndAppendOnly(t *testing.T) {
	base, pin, root, reader := rosterFixture(t)
	pub, other, _ := ed25519.GenerateKey(nil)
	next, ok := base.Add("desk", "local", pub)
	if !ok || !next.Sign(root).Valid(pin) || !next.MayExtend(base) || base.MayExtend(next) || !next.MayExtend(next) ||
		next.Sign(other).Valid(pin) || base.ReportKeys["desk"] != nil {
		t.Fatal("invalid transition")
	}
	stored := next.Sign(root)
	s := RosterCopy{"reader", 6, &stored}
	if !s.Matches(pin, base.ReportKeys["reader"]) || s.Matches(pin, pub) {
		t.Fatal("local binding")
	}
	for _, modify := range []func(*Roster){
		func(r *Roster) { *r = base },
		func(r *Roster) { r.ReportKeys["desk"] = pin.Authority },
		func(r *Roster) { r.ReportKeys["desk"] = r.ReportKeys["owner"] },
		func(r *Roster) { r.ReportKeys["desk"] = make([]byte, 32) },
		func(r *Roster) { delete(r.ReportKeys, "desk") },
		func(r *Roster) { r.Network = "elsewhere" },
		func(r *Roster) { r.Deployment.Contacts[0] = "desk" },
		func(r *Roster) { r.Deployment.AdmissionSource = "desk" },
		func(r *Roster) { r.Deployment.Hosts["reader"] = Host{7, "member", "work"} },
		func(r *Roster) { r.Deployment.Hosts["desk"] = Host{1, "member", "other"} },
		func(r *Roster) { r.Deployment.Generation++ },
		func(r *Roster) { delete(r.Deployment.Hosts, "former") },
	} {
		bad := next
		bad.Deployment.Hosts = maps.Clone(next.Deployment.Hosts)
		bad.ReportKeys = maps.Clone(next.ReportKeys)
		modify(&bad)
		request := func(path string, src, dst any) bool {
			if path == RosterChallenge {
				*dst.(*string) = strings.Repeat("a", 24)
			} else {
				*dst.(*SignedRoster) = bad.Sign(root)
			}
			return true
		}
		if s.Sync(pin, reader, request, func(RosterCopy) error { t.Fatal("invalid update written"); return nil }) == nil ||
			s.Current.Roster.Mark() != next.Mark() {
			t.Fatal("accepted conflicting state")
		}
	}
	nonce := strings.Repeat("x", 24)
	now := time.Now()
	r := RosterReport{"zone", "reader", 6, nonce, now.UnixMilli(), next.Mark()}
	if !next.Accepts(r.Sign(reader), nonce, now) || next.Accepts(r.Sign(other), nonce, now) ||
		next.Accepts(r.Sign(reader), nonce, now.Add(time.Minute)) || next.Accepts(r.Sign(reader), "other", now) {
		t.Fatal("wrong recipient or freshness")
	}
	r.Incarnation--
	if next.Accepts(r.Sign(reader), nonce, now) {
		t.Fatal("old device identity")
	}
}

func TestRosterSizeBoundary(t *testing.T) {
	base, pin, root, _ := rosterFixture(t)
	for len(base.Deployment.Hosts) < 128 {
		id := fmt.Sprintf("m%047d", len(base.Deployment.Hosts))
		base.Deployment.Hosts[id] = Host{MaxRevision, "member", strings.Repeat("s", 48)}
		base.ReportKeys[id], _, _ = ed25519.GenerateKey(nil)
	}
	signed := base.Sign(root)
	raw, _ := json.Marshal(signed)
	var dst SignedRoster
	if len(raw) <= 8192 || Decode(raw, &dst) == nil || DecodeRoster(raw, &dst) != nil || !dst.Valid(pin) ||
		DecodeRoster(append(raw, raw...), &dst) == nil {
		t.Fatal("bounded comparison messages")
	}
	t.Logf("128 records including relay and tombstone: %d bytes", len(raw))
	pub, _, _ := ed25519.GenerateKey(nil)
	next, _ := base.Add("overflow", "place", pub)
	if next.Sign(root).Valid(pin) {
		t.Fatal("unbounded roster")
	}
}
