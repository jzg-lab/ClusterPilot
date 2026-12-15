package mesh

import (
	"bytes"
	"crypto/ed25519"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"maps"
	"time"
)

// The comparison channel has no path to EasyTier, service grants or the
// active link policy. Its signing identity is separate from all three.
const RosterChallenge = "/links/v1/roster/challenge"
const RosterEndpoint = "/links/v1/roster"
const RosterLimit = 64 << 10

type RosterPin struct {
	Network    string            `json:"network"`
	Controller string            `json:"controller"`
	Authority  ed25519.PublicKey `json:"authority"`
}

type Roster struct {
	Network    string                       `json:"network"`
	Deployment Deployment                   `json:"deployment"`
	ReportKeys map[string]ed25519.PublicKey `json:"reportKeys"`
}

type SignedRoster struct {
	Roster    Roster `json:"roster"`
	Signature []byte `json:"signature"`
}

type RosterMark struct {
	Generation uint64 `json:"generation"`
	Digest     string `json:"digest"`
}

func usableKey(key ed25519.PublicKey) bool {
	return len(key) == ed25519.PublicKeySize && !bytes.Equal(key, make([]byte, ed25519.PublicKeySize))
}

func (pin RosterPin) Valid() bool {
	return label(pin.Network) && label(pin.Controller) && usableKey(pin.Authority)
}

func (r Roster) message() []byte {
	raw, _ := json.Marshal(r)
	return append([]byte("clusterpilot/comparison/roster/v1\x00"), raw...)
}

func (r Roster) Mark() RosterMark {
	sum := sha256.Sum256(r.message())
	return RosterMark{r.Deployment.Generation, hex.EncodeToString(sum[:])}
}

func (r Roster) Sign(key ed25519.PrivateKey) SignedRoster {
	return SignedRoster{r, ed25519.Sign(key, r.message())}
}

func (s SignedRoster) Valid(pin RosterPin) bool {
	r := s.Roster
	if !pin.Valid() || r.Network != pin.Network || r.Deployment.Controller != pin.Controller ||
		len(r.Deployment.Hosts) > 128 || !ed25519.Verify(pin.Authority, r.message(), s.Signature) {
		return false
	}
	t, err := NewTopology(r.Deployment)
	if err != nil || len(r.ReportKeys) != len(t.members) {
		return false
	}
	seen := map[string]bool{string(pin.Authority): true}
	for _, id := range t.members {
		key := r.ReportKeys[id]
		if !usableKey(key) || seen[string(key)] {
			return false
		}
		seen[string(key)] = true
	}
	return true
}

// Add constructs a proposal from the operator's last accepted version.
// It has no input for a role, address, service, replacement or grant.
func (r Roster) Add(id, domain string, key ed25519.PublicKey) (Roster, bool) {
	if r.Deployment.Hosts == nil || r.ReportKeys == nil || r.Deployment.Hosts[id].Kind != "" ||
		!label(id) || !label(domain) || !usableKey(key) || r.Deployment.Generation >= MaxRevision {
		return Roster{}, false
	}
	r.Deployment.Hosts = maps.Clone(r.Deployment.Hosts)
	r.ReportKeys = maps.Clone(r.ReportKeys)
	r.Deployment.Generation++
	r.Deployment.Hosts[id] = Host{Incarnation: 1, Kind: "member", Domain: domain}
	r.ReportKeys[id] = bytes.Clone(key)
	return r, true
}

// MayExtend is for verified rosters only. A returning device can have missed
// several approvals. Every prior assignment (including tombstones) must stay.
func (r Roster) MayExtend(old Roster) bool {
	a, b := r.Deployment, old.Deployment
	if r.Network != old.Network || a.Generation < b.Generation || len(a.Hosts) < len(b.Hosts) ||
		a.Generation-b.Generation != uint64(len(a.Hosts)-len(b.Hosts)) ||
		a.Controller != b.Controller || a.Contacts != b.Contacts ||
		a.AdmissionSource != b.AdmissionSource || a.PublisherRelay != b.PublisherRelay {
		return false
	}
	for id, h := range b.Hosts {
		if a.Hosts[id] != h || !bytes.Equal(r.ReportKeys[id], old.ReportKeys[id]) {
			return false
		}
	}
	for id, h := range a.Hosts {
		if _, found := b.Hosts[id]; !found && (h.Kind != "member" || h.Incarnation != 1 || !label(h.Domain)) {
			return false
		}
	}
	return true
}

type RosterReport struct {
	Network     string     `json:"network"`
	Node        string     `json:"node"`
	Incarnation uint64     `json:"incarnation"`
	Boot        string     `json:"boot"`
	At          int64      `json:"atMs"`
	Stored      RosterMark `json:"stored"`
}

type RosterPacket struct {
	Report    RosterReport `json:"report"`
	Signature []byte       `json:"signature"`
}

func (r RosterReport) message() []byte {
	raw, _ := json.Marshal(r)
	return append([]byte("clusterpilot/comparison/receipt/v1\x00"), raw...)
}

func (r RosterReport) Sign(key ed25519.PrivateKey) RosterPacket {
	return RosterPacket{r, ed25519.Sign(key, r.message())}
}

func (r Roster) Recognizes(p RosterPacket) bool {
	m := p.Report
	h := r.Deployment.Hosts[m.Node]
	key := r.ReportKeys[m.Node]
	return m.Network == r.Network && len(m.Boot) == 24 && m.At > 0 &&
		h.Kind == "member" && h.Incarnation == m.Incarnation && usableKey(key) &&
		ed25519.Verify(key, m.message(), p.Signature)
}

func (r Roster) Accepts(p RosterPacket, boot string, now time.Time) bool {
	m := p.Report
	return m.Boot == boot && m.At >= now.Add(-MaxAge).UnixMilli() && m.At <= now.Add(5*time.Second).UnixMilli() &&
		r.Recognizes(p) && (m.Stored == (RosterMark{}) || m.Stored == r.Mark() ||
		m.Stored.Generation > 0 && m.Stored.Generation < r.Deployment.Generation && checksum(m.Stored.Digest))
}

var errRoster = errors.New("cannot confirm stored comparison roster")

type RosterCopy struct {
	Node        string        `json:"node"`
	Incarnation uint64        `json:"incarnation"`
	Current     *SignedRoster `json:"current,omitempty"`
}

func (s RosterCopy) Matches(pin RosterPin, key ed25519.PublicKey) bool {
	if !label(s.Node) || s.Incarnation == 0 || s.Incarnation > MaxRevision || !pin.Valid() {
		return false
	}
	if s.Current == nil {
		return true
	}
	r := s.Current.Roster
	return s.Current.Valid(pin) && r.Deployment.Hosts[s.Node].Incarnation == s.Incarnation &&
		bytes.Equal(r.ReportKeys[s.Node], key)
}

// At most two exchanges. An ack is only signed after a successful durable
// save. If the ack or its reply is lost, the next invocation reports the
// stored version without reinstalling it or asking for a new membership.
func (s *RosterCopy) Sync(pin RosterPin, key ed25519.PrivateKey, exchange func(string, any, any) bool, save func(RosterCopy) error) error {
	if len(key) != ed25519.PrivateKeySize {
		return errRoster
	}
	pub := key.Public().(ed25519.PublicKey)
	if !s.Matches(pin, pub) {
		return errRoster
	}
	var sent int64
	for i := 0; i < 2; i++ {
		report := RosterReport{Network: pin.Network, Node: s.Node, Incarnation: s.Incarnation}
		if s.Current != nil {
			report.Stored = s.Current.Roster.Mark()
		}
		if !exchange(RosterChallenge, struct{}{}, &report.Boot) || len(report.Boot) != 24 {
			return errRoster
		}
		report.At = max(time.Now().UnixMilli(), sent+1)
		sent = report.At
		var received SignedRoster
		if !exchange(RosterEndpoint, report.Sign(key), &received) {
			return errRoster
		}
		next := *s
		next.Current = &received
		if !next.Matches(pin, pub) || s.Current != nil && !received.Roster.MayExtend(s.Current.Roster) {
			return errRoster
		}
		if report.Stored == received.Roster.Mark() {
			return nil
		}
		if i != 0 || save(next) != nil {
			return errRoster
		}
		*s = next
	}
	return errRoster
}
