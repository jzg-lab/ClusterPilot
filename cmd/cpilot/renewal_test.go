package main

import (
	"errors"
	"testing"
	"time"
)

func TestRenewalAllowsStatusAndStopButExcludesMembershipChanges(t *testing.T) {
	a := app{root: t.TempDir()}
	proposal, err := a.beginRenewal()
	must(t, err)
	defer proposal.Close()
	if _, err := a.beginRenewal(); !errors.Is(err, errBusy) {
		t.Fatalf("concurrent renewal did not see pending proposal: %v", err)
	}
	for _, action := range []string{"status", "stop", "restart", "sample", "allow-sample", "doctor"} {
		if changesMembership(action) {
			t.Fatalf("background renewal prevents %s", action)
		}
	}
	for _, action := range []string{"approve", "accept", "import", "sync", "recover", "managers", "publishers", "contacts", "move", "retire", "renew"} {
		if !changesMembership(action) {
			t.Fatalf("concurrent local proposal allowed for %s", action)
		}
	}
	admin, err := lock(a.path("admin.lock"))
	must(t, err)
	defer admin.Close()
	now := time.Now().Unix()
	status := report{"device": "manager", "enrolled": true, "managers": []any{"manager"},
		"expires_unix": float64(now + 600), "publication_valid": true}
	r, err := a.renewalStatus(status, true, now)
	must(t, err)
	if r["state"] != "proposal_in_progress" {
		t.Fatalf("pending proposal is not reported: %v", r)
	}
	status["enrolled"] = false
	r, err = a.renewalStatus(status, true, now)
	must(t, err)
	if r["state"] != "not_a_current_manager" {
		t.Fatalf("replaced local identity inherited the new one's role: %v", r)
	}
}

func TestAutomaticRenewalAuditRequiresOwnExactDecision(t *testing.T) {
	var s snapshot
	s.Status.Device = "manager"
	s.Status.Head = head{Version: 8, Digest: "previous"}
	s.Plan.Expires = 100
	readback := report{"head": report{"version": float64(9), "digest": "new"}, "expires_unix": float64(200)}
	for _, tc := range []struct{ outcome, approved, digest, event string }{
		{"committed", "manager", "new", "automatic_renewal_committed"},
		{"recovered_previous", "peer", "new", "automatic_renewal_recovered"},
		{"already_committed", "manager", "new", "automatic_renewal_observed"},
		{"committed", "peer", "new", "automatic_renewal_observed"},
		{"committed", "manager", "other", "automatic_renewal_observed"},
		{"", "", "", "automatic_renewal_observed"},
	} {
		result := report{"decided": report{"version": float64(9), "digest": tc.digest},
			"outcome": tc.outcome, "approved_by": tc.approved}
		event, _ := renewalEvent(s, result, readback)
		if event != tc.event {
			t.Fatalf("outcome %v got event %s", tc, event)
		}
	}
	readback["expires_unix"] = float64(100)
	event, fields := renewalEvent(s, nil, readback)
	if event != "automatic_renewal_observed" || fields["extended"] != false {
		t.Fatalf("new membership misattributed as renewal: %s %v", event, fields)
	}
	readback["head"] = report{"version": float64(8), "digest": "previous"}
	if event, _ := renewalEvent(s, nil, readback); event != "" {
		t.Fatal("no decision advanced")
	}
}
