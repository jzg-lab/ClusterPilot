package main

import (
	"bytes"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"maps"
	"os"
	"slices"
	"sync"
	"time"

	"clusterpilot/web/mesh"
)

const (
	rosterStatusPath  = "/api/network/roster"
	rosterApprovePath = "/api/network/roster/approve"
)

func rosterPath(path string) bool { return path == rosterStatusPath || path == rosterApprovePath }

// This ledger only records delivery of a comparison roster. The live network,
// active contact order, grants and exit evidence never consume it.
type rosterControl struct {
	boot            string
	mu              sync.Mutex
	pin             mesh.RosterPin
	file, candidate string
	state           rosterState
	last            map[string]int64
}

type rosterDecision struct {
	Previous mesh.RosterMark `json:"previous"`
	Mark     mesh.RosterMark `json:"mark"`
	Node     string          `json:"node"`
	At       int64           `json:"atMs"`
	Actor    string          `json:"browserId"`
}

type rosterState struct {
	Active   mesh.SignedRoster            `json:"active"`
	Changes  []rosterDecision             `json:"changes,omitempty"`
	Receipts map[string]mesh.RosterPacket `json:"receipts,omitempty"`
}

func rosterFile(path string, private bool, dst any) error {
	bad := errors.New("invalid roster file")
	fi, err := os.Lstat(path)
	if err != nil {
		return err
	}
	limit := int64(mesh.RosterLimit)
	if private {
		limit *= 4 // Up to 128 signed receipts and the admission history.
	}
	if !fi.Mode().IsRegular() || fi.Size() > limit || fi.Mode().Perm()&0022 != 0 ||
		private && fi.Mode().Perm()&0077 != 0 {
		return bad
	}
	raw, err := os.ReadFile(path)
	if err != nil || int64(len(raw)) > limit || json.Unmarshal(raw, dst) != nil {
		return bad
	}
	canonical, err := json.Marshal(dst)
	if err != nil || !bytes.Equal(bytes.TrimSpace(raw), canonical) {
		return bad
	}
	return nil
}

func loadRoster(pin, file, candidate string) *rosterControl {
	c := &rosterControl{boot: randomID(18), file: file, candidate: candidate, last: map[string]int64{}}
	if rosterFile(pin, false, &c.pin) != nil || rosterFile(file, true, &c.state) != nil ||
		!c.state.Active.Valid(c.pin) {
		return nil
	}
	r := c.state.Active.Roster
	if r.Deployment.Generation != 1+uint64(len(c.state.Changes)) {
		return nil
	}
	for id, p := range c.state.Receipts {
		if id != p.Report.Node || !c.known(id, p.Report.Stored) || !r.Recognizes(p) {
			return nil
		}
	}
	// Replay the additions backwards to validate the entire decision history.
	r.Deployment.Hosts = maps.Clone(r.Deployment.Hosts)
	r.ReportKeys = maps.Clone(r.ReportKeys)
	for i := len(c.state.Changes) - 1; i >= 0; i-- {
		d := c.state.Changes[i]
		h := r.Deployment.Hosts[d.Node]
		if d.Mark != r.Mark() || h.Incarnation != 1 || h.Kind != "member" || h.Domain == "" ||
			len(d.Actor) != 22 || d.At <= 0 || i > 0 && d.At < c.state.Changes[i-1].At {
			return nil
		}
		delete(r.ReportKeys, d.Node)
		delete(r.Deployment.Hosts, d.Node)
		r.Deployment.Generation--
		if d.Previous != r.Mark() {
			return nil
		}
	}
	if _, err := mesh.NewTopology(r.Deployment); err != nil {
		return nil
	}
	return c
}

// A device may skip versions while asleep. Do not mix a receipt from a
// different branch or from before the device was admitted into the ledger.
func (c *rosterControl) known(id string, mark mesh.RosterMark) bool {
	if mark == c.state.Active.Roster.Mark() {
		return true
	}
	if mark.Generation == 0 || mark.Generation > uint64(len(c.state.Changes)) {
		return false
	}
	changes := c.state.Changes[mark.Generation-1:]
	if changes[0].Previous != mark {
		return false
	}
	for _, ch := range changes {
		if id == ch.Node {
			return false
		}
	}
	return true
}

type rosterMember struct {
	Node            string `json:"node"`
	Incarnation     uint64 `json:"incarnation"`
	Domain          string `json:"domain"`
	Fingerprint     string `json:"reportFingerprint"`
	SavedAt         int64  `json:"savedAtMs,omitempty"`
	SavedGeneration uint64 `json:"savedGeneration,omitempty"`
}
type rosterCandidate struct {
	Mark   mesh.RosterMark `json:"mark"`
	Member rosterMember    `json:"member"`
}
type rosterView struct {
	ComparisonOnly bool             `json:"comparisonOnly"`
	Network        string           `json:"network"`
	Mark           mesh.RosterMark  `json:"mark"`
	Members        []rosterMember   `json:"members"`
	Candidate      *rosterCandidate `json:"candidate,omitempty"`
	Proposal       string           `json:"proposal"`
}

func rosterIdentity(r mesh.Roster, id string) rosterMember {
	h := r.Deployment.Hosts[id]
	sum := sha256.Sum256(r.ReportKeys[id])
	return rosterMember{Node: id, Incarnation: h.Incarnation, Domain: h.Domain, Fingerprint: hex.EncodeToString(sum[:])}
}

func (c *rosterControl) proposed() (mesh.SignedRoster, string, string) {
	var s mesh.SignedRoster
	err := rosterFile(c.candidate, false, &s)
	if errors.Is(err, os.ErrNotExist) {
		return mesh.SignedRoster{}, "", "none"
	}
	old := c.state.Active.Roster
	if err != nil || !s.Valid(c.pin) || !s.Roster.MayExtend(old) {
		return mesh.SignedRoster{}, "", "invalid"
	}
	if s.Roster.Mark() == old.Mark() {
		return mesh.SignedRoster{}, "", "approved"
	}
	if s.Roster.Deployment.Generation == old.Deployment.Generation+1 {
		for node := range s.Roster.Deployment.Hosts {
			if _, exists := old.Deployment.Hosts[node]; !exists {
				return s, node, "pending"
			}
		}
	}
	return mesh.SignedRoster{}, "", "invalid"
}

func (c *rosterControl) view() rosterView {
	r := c.state.Active.Roster
	s, node, status := c.proposed()
	v := rosterView{ComparisonOnly: true, Network: r.Network, Mark: r.Mark(), Proposal: status}
	if status == "pending" {
		v.Candidate = &rosterCandidate{s.Roster.Mark(), rosterIdentity(s.Roster, node)}
	}
	for _, id := range slices.Sorted(maps.Keys(r.ReportKeys)) {
		row := rosterIdentity(r, id)
		row.SavedAt = c.state.Receipts[id].Report.At
		row.SavedGeneration = c.state.Receipts[id].Report.Stored.Generation
		v.Members = append(v.Members, row)
	}
	return v
}

func (c *rosterControl) save(next rosterState) bool {
	var disk rosterState
	if rosterFile(c.file, true, &disk) != nil {
		return false
	}
	before, _ := json.Marshal(c.state)
	actual, _ := json.Marshal(disk)
	if !bytes.Equal(before, actual) {
		return false
	}
	raw, err := json.Marshal(next)
	if err != nil || len(raw) > 4*mesh.RosterLimit || writePrivate(c.file, raw) != nil {
		return false
	}
	c.state = next
	return true
}

func (c *rosterControl) approve(x netInput, actor string, now time.Time) int {
	old := c.state.Active.Roster.Mark()
	if old.Generation == x.revision+1 && old.Digest == x.digest {
		return 200
	}
	s, id, status := c.proposed()
	if old.Generation != x.revision || status != "pending" || s.Roster.Mark().Digest != x.digest ||
		len(actor) != 22 || now.UnixMilli() <= 0 {
		return 409
	}
	history := c.state.Changes
	if len(history) > 0 && history[len(history)-1].At > now.UnixMilli() {
		return 409
	}
	history = append(slices.Clone(history), rosterDecision{old, s.Roster.Mark(), id, now.UnixMilli(), actor})
	if !c.save(rosterState{Active: s, Changes: history, Receipts: c.state.Receipts}) {
		return 503
	}
	return 200
}

func (c *rosterControl) exchange(p mesh.RosterPacket, now time.Time) (mesh.SignedRoster, bool) {
	c.mu.Lock()
	defer c.mu.Unlock()
	m := p.Report
	if !c.state.Active.Roster.Accepts(p, c.boot, now) || m.At <= c.last[m.Node] ||
		m.Stored.Generation != 0 && !c.known(m.Node, m.Stored) {
		return mesh.SignedRoster{}, false
	}
	// A pull is not a receipt. Only a subsequent signed report of the exact
	// locally persisted version can acknowledge it. Preserve the first proof.
	if m.Stored == c.state.Active.Roster.Mark() && c.state.Receipts[m.Node].Report.Stored != m.Stored {
		next := c.state
		next.Receipts = maps.Clone(c.state.Receipts)
		if next.Receipts == nil {
			next.Receipts = map[string]mesh.RosterPacket{}
		}
		next.Receipts[m.Node] = p
		if !c.save(next) {
			return mesh.SignedRoster{}, false
		}
	}
	c.last[m.Node] = m.At
	return c.state.Active, true
}
