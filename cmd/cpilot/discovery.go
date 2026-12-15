package main

import (
	"encoding/json"
	"strings"
	"time"
)

// Bound retries to the initial discovery of an outbound-only member.
// Do not disturb a listener, a publisher or a path to a different member.
type coldDiscovery struct {
	next     time.Time
	attempts int
	empty    int
	finished bool
}

type observation struct {
	Head     head
	At       int64    `json:"observed_unix"`
	Contacts []string `json:"contact_sessions"`
	Members  []string `json:"member_routes"`
}

func (d *coldDiscovery) due(now time.Time, s snapshot, p profile) bool {
	if d.finished || d.attempts >= 2 || p.Publisher || p.Listen != "" || len(p.Peers) == 0 || len(s.Plan.Devices) < 2 {
		return false
	}
	if d.next.IsZero() {
		d.next = now.Add(6 * time.Second)
	}
	return !now.Before(d.next)
}

func (d *coldDiscovery) observe(now time.Time, h head, view observation, contactResponded bool) bool {
	d.next = now.Add(5 * time.Second)
	if view.Head != h || view.At > now.Unix() || now.Unix()-view.At > 5 || view.Members == nil || view.Contacts == nil {
		d.empty = 0
		return false
	}
	if len(view.Members) > 0 {
		d.finished = true
		return false
	}
	if len(view.Contacts) == 0 && !contactResponded {
		d.empty = 0
		return false
	}
	d.empty++
	if d.finished || d.empty < 3 || d.attempts >= 2 {
		return false
	}
	d.empty = 0
	d.attempts++
	d.next = now.Add(time.Duration(d.attempts*10) * time.Second)
	return true
}

// When a publisher is missing, a reachable relay can lack a mesh session.
// The port check is a retry hint only. A TCP connection grants no trust.
func (p profile) contactResponded() bool {
	for _, peer := range p.Peers {
		if endpoint, ok := strings.CutPrefix(peer, "tcp://"); ok && ready(endpoint) {
			return true
		}
	}
	return false
}

func (a app) stalled(d *coldDiscovery, s snapshot, p profile) bool {
	if !d.due(time.Now(), s, p) {
		return false
	}
	var view observation
	raw, err := a.call(a.netdir(), "discovery")
	if err != nil || json.Unmarshal(raw, &view) != nil {
		d.next = time.Now().Add(5 * time.Second)
		d.empty = 0
		return false
	}
	hint := len(view.Members) == 0 && len(view.Contacts) == 0 && p.contactResponded()
	if !d.observe(time.Now(), s.Status.Head, view, hint) {
		return false
	}
	// Require one final, same-version read before restarting a local process.
	// Any newer view, including a revocation, is handled by the regular loop.
	raw, err = a.call(a.netdir(), "discovery")
	var fresh observation
	if err != nil || json.Unmarshal(raw, &fresh) != nil || fresh.Head != s.Status.Head || fresh.Members == nil ||
		len(fresh.Members) > 0 || len(fresh.Contacts) == 0 && !p.contactResponded() {
		return false
	}
	return a.audit("retry_discovery", report{"attempt": d.attempts, "version": s.Status.Head.Version}) == nil
}
