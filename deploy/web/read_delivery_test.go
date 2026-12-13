package main

import (
	"clusterpilot/web/mesh"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

func TestExactDeliveryEvidence(t *testing.T) {
	h := makeNet(t)
	n := h.g.network
	now := time.Now().UTC().Truncate(time.Millisecond)
	file := filepath.Join(t.TempDir(), "delivery.json")
	n.readFile = file
	base := deliveryRecord{Observed: now.UnixMilli(), Version: 3, Recipients: []deliveryRecipient{{"B", true}, {"C", true}},
		RouteListed: true, DeviceUntil: now.Add(18 * time.Second).UnixMilli(), WindowConfirmed: true, WindowUntil: now.Add(35 * time.Second).UnixMilli()}
	view := func(v deliveryRecord, expected string) removal {
		t.Helper()
		if err := os.WriteFile(file, []byte(marshal(v)), 0644); err != nil {
			t.Fatal(err)
		}
		s := n.view(now)
		if s.ReadDelivery == nil || s.ReadDelivery.State != expected {
			t.Fatalf("want %s got %+v", expected, s.ReadDelivery)
		}
		if n.assess(s, "Mac", now).ReadDelivery != nil || n.assess(s, "D", now).ReadDelivery != nil {
			t.Fatal("unrelated scope")
		}
		r := n.assess(s, "B", now)
		if r.CanRemove || !strings.Contains(marshal(r.Unknown), "withdrawal_receipts") {
			t.Fatal("grant treated as authority to remove")
		}
		return r
	}
	good := view(base, "confirmed")
	if good.ValidUntil != base.DeviceUntil || !strings.Contains(marshal(good.Blockers), "active_peer_grant") {
		t.Fatal("lost cutoff or active grant")
	}
	stale := base
	stale.Observed = now.Add(-deliveryLifetime).UnixMilli()
	if p := view(stale, "unknown"); p.Evidence == good.Evidence || !strings.Contains(marshal(p.Unknown), "read_delivery_unknown") {
		t.Fatal("stale delivery")
	}
	stale = base
	stale.WindowUntil = now.UnixMilli()
	view(stale, "expired")
	stale = base
	stale.Recipients = []deliveryRecipient{{"B", true}, {"B", true}}
	view(stale, "unknown")
	stale = base
	stale.Recipients = []deliveryRecipient{{"B", false}, {"C", true}}
	if p := view(stale, "pending"); !strings.Contains(marshal(p.Unknown), "read_withdrawal_unconfirmed") {
		t.Fatal("one ack treated as enough")
	}
	stale = base
	stale.Withdraw = true
	stale.WindowUntil = 0
	view(stale, "pending")
	stale.RouteListed = false
	view(stale, "withdrawn")
	stale.WindowConfirmed = false
	view(stale, "pending")
	if err := os.Chmod(file, 0666); err != nil {
		t.Fatal(err)
	}
	if delivery(file, now).State != "unknown" {
		t.Fatal("writable evidence")
	}
}

func TestPublisherIndependence(t *testing.T) {
	s := snapshot{topology: mesh.Pilot(), Publishers: []string{"B", "A"}}
	r := preview(s, "B")
	if !strings.Contains(marshal(r.Blockers), "no_independent_publisher") || r.CanRemove {
		t.Fatal("A alone cannot cover a simultaneous outage")
	}
	if strings.Contains(marshal(preview(s, "D").Blockers), "no_independent_publisher") {
		t.Fatal("D never published")
	}
}
