package main

import "time"

// The browser can only ask if an earlier report is still current. An
// observation never locks a slot, changes a policy or authorizes removal.
// Entries disappear on gateway restart and are bounded per gateway.
type exitReview struct {
	id, owner, node, evidence string
	revision                  uint64
	observed, until           int64
}

func (n *network) review(v removal, owner, prior string, now time.Time) (removal, int) {
	at := now.UnixMilli()
	if v.ValidUntil <= at {
		return removal{}, 409
	}
	if prior != "" {
		for _, seen := range n.reviews {
			if seen.id == prior && seen.owner == owner && seen.node == v.Node &&
				seen.revision == v.Revision && seen.evidence == v.Evidence &&
				seen.observed <= at && at < seen.until {
				v.ReviewID = seen.id
				v.Rechecked = true
				v.ValidUntil = min(seen.until, v.ValidUntil)
				return v, 200
			}
		}
		return removal{}, 409
	}
	v.ReviewID = randomID(18)
	n.reviews[n.nextReview] = exitReview{v.ReviewID, owner, v.Node, v.Evidence, v.Revision, at, v.ValidUntil}
	n.nextReview = (n.nextReview + 1) % len(n.reviews)
	return v, 200
}

// A controller may attest to one executor only. A blank row must never
// imply that there is no work elsewhere on the same machine.
type executorView struct {
	Stage     string `json:"stage,omitempty"`
	Change    string `json:"change,omitempty"`
	Node      string `json:"node"`
	At        int64  `json:"observedAtMs"`
	Draining  bool   `json:"draining"`
	Free      int    `json:"freeSlots"`
	Accepted  int    `json:"accepted"`
	Unsettled int    `json:"unsettled"`
}

// Distinguish existing results, currently running work and routing.
// A client should continue looking up the original ID after a loss.
func (v *removal) nextAction() string {
	for _, r := range []struct{ reason, next string }{
		{"unsettled_result", "reconcile_results"},
		{"in_flight", "wait_for_receipts"},
		{"project_copy_unverified", "verify_project_copy"},
		{"no_independent_copy", "verify_replica"},
		{"capacity_exhausted", "verify_capacity"},
		{"no_approved_provider", "verify_provider"},
		{"publisher_on_member", "handoff_publisher"},
		{"sole_admission_publisher", "verify_publisher"},
		{"no_independent_publisher", "verify_publisher"},
		{"no_alternate_link", "verify_alternate"},
		{"replace_contact", "verify_alternate"},
		{"active_peer_grant", "review_grants"},
	} {
		for _, f := range v.Blockers {
			if f.Reason == r.reason {
				return r.next
			}
		}
	}
	return "refresh_evidence"
}
