package main

import (
	"crypto/ed25519"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"io"
	"net/netip"
	"strconv"
	"strings"
	"time"

	"clusterpilot/web/mesh"
)

// Provisioned locally. Endpoints are compared with connector list, never dialed.
type observationConfig struct {
	Roster     mesh.RosterMark   `json:"roster"`
	Instance   string            `json:"instance"`
	Portal     uint16            `json:"portal"`
	Addresses  map[string]string `json:"addresses"`
	RelayNames map[string]string `json:"relayNames"`
	Contacts   map[string]string `json:"contacts"`
}

type runtimeNode struct {
	Instance string `json:"inst_id"`
	Address  string `json:"ipv4_addr"`
	PeerID   uint32 `json:"peer_id"`
}

func (c observationConfig) valid(t mesh.Topology, self string) bool {
	if c.Instance == "" || c.Portal == 0 || !t.Member(self) ||
		!(inventory{t, c.Addresses, c.RelayNames}).valid() {
		return false
	}
	seen := map[netip.AddrPort]bool{}
	for _, id := range t.Contacts() {
		if id == self {
			continue
		}
		value, ok := strings.CutPrefix(c.Contacts[id], "tcp://")
		addr, err := netip.ParseAddrPort(value)
		if !ok || err != nil || addr.String() != value || addr.Port() == 0 || !addr.Addr().Is4() ||
			seen[addr] || !(addr.Addr().IsGlobalUnicast() || addr.Addr().IsLoopback()) {
			return false
		}
		seen[addr] = true
	}
	return len(c.Contacts) == len(seen)
}

// Pair-specific evidence only. The report key authenticates an observation,
// never a connection, a new member or permission to use a service.
type pathObservation struct {
	From        string          `json:"from"`
	To          string          `json:"to"`
	Incarnation uint64          `json:"incarnation"`
	Roster      mesh.RosterMark `json:"roster"`
	At          int64           `json:"observedAtMs"`
	Via         string          `json:"via"`
	Binding     string          `json:"binding,omitempty"`
}
type observedPath struct {
	Observation pathObservation `json:"observation"`
	Signature   []byte          `json:"signature"`
}

func (p pathObservation) message() []byte {
	raw, _ := json.Marshal(p)
	return append([]byte("clusterpilot/comparison/path/v1\x00"), raw...)
}

// Include both EasyTier runtime peer IDs, not just reusable private addresses.
// Exclude unrelated members and per-host connector URLs from the comparison.
func (c observationConfig) binding(p pathObservation, peers map[string]peer) string {
	ids := []string{p.From, p.To}
	if ids[0] > ids[1] {
		ids[0], ids[1] = ids[1], ids[0]
	}
	switch p.Via {
	case "absent", "unknown":
		return ""
	case "direct":
	default:
		ids = append(ids, p.Via)
	}
	fields := []string{"clusterpilot/comparison/binding/v1", p.Roster.Digest}
	for _, id := range ids {
		v := peers[id].ID
		n, err := strconv.ParseUint(v, 10, 32)
		if err != nil || n == 0 || strconv.FormatUint(n, 10) != v {
			return ""
		}
		fields = append(fields, id, c.Addresses[id], c.RelayNames[id], v)
	}
	raw, _ := json.Marshal(fields)
	digest := sha256.Sum256(raw)
	return hex.EncodeToString(digest[:])
}

// Compare only EasyTier runtime neighbors and routes. Connector list describes
// configured seeds, so requiring it here would confuse discovery with reachability.
func rosterPaths(inv inventory, role string, cli rpc) (mesh.Report, map[string]peer, bool) {
	peers, ok := inv.peers(cli, role)
	if !ok {
		return mesh.Report{}, nil, false
	}
	r := mesh.Report{Node: role, Links: map[string]string{}, Paths: map[string]string{}}
	for _, id := range inv.topology.Contacts() {
		if id == role {
			r.Links[id] = "self"
			continue
		}
		if peers[id].Cost == "p2p" {
			r.Links[id] = "up"
		} else {
			r.Links[id] = "unknown"
		}
	}
	for _, id := range inv.topology.Members() {
		if id != role {
			r.Paths[id] = "unknown"
		}
	}
	inv.routes(cli, &r, peers)
	return r, peers, true
}

// Call only after verifying the durable local RosterCopy. The local instance
// must remain the same even if a process restarts on the same portal.
func rosterSampleFailure() (pathObservation, error) { return pathObservation{}, unavailable }

func (c observationConfig) sample(s mesh.RosterCopy, other string, cli rpc) (pathObservation, error) {
	if s.Current == nil || c.Roster != s.Current.Roster.Mark() || s.Node == other {
		return rosterSampleFailure()
	}
	t, err := mesh.NewTopology(s.Current.Roster.Deployment)
	if err != nil || !c.valid(t, s.Node) || !t.Member(other) {
		return rosterSampleFailure()
	}
	start := time.Now()
	var first, last runtimeNode
	if !cli(&first, "node") || first.Instance != c.Instance || first.PeerID == 0 {
		return rosterSampleFailure()
	}
	prefix, err := netip.ParsePrefix(first.Address)
	if err != nil || prefix.Addr().String() != c.Addresses[s.Node] {
		return rosterSampleFailure()
	}
	inv := inventory{t, c.Addresses, c.RelayNames}
	r, peers, ok := rosterPaths(inv, s.Node, cli)
	if !ok {
		return rosterSampleFailure()
	}
	if peers == nil {
		return rosterSampleFailure()
	}
	if _, ok := peers[s.Node]; !ok {
		return rosterSampleFailure()
	}
	if peers[s.Node].ID != strconv.FormatUint(uint64(first.PeerID), 10) {
		return rosterSampleFailure()
	}
	if !cli(&last, "node") {
		return rosterSampleFailure()
	}
	if first != last {
		return rosterSampleFailure()
	}
	if time.Since(start) > mesh.MaxAge {
		return rosterSampleFailure()
	}
	p := pathObservation{From: s.Node, To: other, Incarnation: s.Incarnation,
		Roster: c.Roster, At: start.UnixMilli(), Via: r.Paths[other]}
	p.Binding = c.binding(p, peers)
	if p.Binding == "" && p.Via != "absent" {
		p.Via = "unknown"
	}
	return p, nil
}

func (p pathObservation) compare(r mesh.Roster, other observedPath, now time.Time) string {
	q := other.Observation
	pub := r.ReportKeys[p.To]
	from, to := r.Deployment.Hosts[p.From], r.Deployment.Hosts[p.To]
	if p.Roster != r.Mark() || from.Kind != "member" || to.Kind != "member" || p.From == p.To ||
		p.Incarnation != from.Incarnation || q.From != p.To || q.To != p.From ||
		q.Roster != p.Roster || q.Incarnation != to.Incarnation ||
		len(pub) != ed25519.PublicKeySize || !ed25519.Verify(pub, q.message(), other.Signature) {
		return "unknown"
	}
	for _, at := range []int64{p.At, q.At} {
		if at < now.Add(-mesh.MaxAge).UnixMilli() || at > now.Add(5*time.Second).UnixMilli() {
			return "unknown"
		}
	}
	skew := p.At - q.At
	if skew < 0 {
		skew = -skew
	}
	if time.Duration(skew)*time.Millisecond > 5*time.Second {
		return "unknown"
	}
	validBinding := len(p.Binding) == 64
	if validBinding {
		_, err := hex.DecodeString(p.Binding)
		validBinding = err == nil && strings.ToLower(p.Binding) == p.Binding
	}
	validVia := p.Via == "direct" || p.Via == "absent" || p.Via == "unknown" ||
		p.Via == r.Deployment.Contacts[0] || p.Via == r.Deployment.Contacts[1]
	if q.Via != p.Via || q.Binding != p.Binding || !validVia ||
		(p.Binding == "" && p.Via != "absent" && p.Via != "unknown") ||
		(p.Binding != "" && !validBinding) {
		return "unknown"
	}
	return p.Via
}

func inspectRoster(s mesh.RosterCopy, key ed25519.PrivateKey, binary, other string, compare bool, in io.Reader, out io.Writer, cli rpc) error {
	var remote observedPath
	if compare {
		data, err := io.ReadAll(io.LimitReader(in, 2049))
		if err != nil || len(data) > 2048 || mesh.Decode(data, &remote) != nil {
			return unavailable
		}
	}
	raw, err := readBoundedPrivate("roster-observer.json", mesh.RosterLimit)
	var c observationConfig
	if err != nil || mesh.DecodeRoster(raw, &c) != nil {
		return unavailable
	}
	if cli == nil {
		cli = newCLI(binary, strconv.Itoa(int(c.Portal)))
	}
	p, err := c.sample(s, other, cli)
	if err != nil {
		return err
	}
	if compare {
		via := p.compare(s.Current.Roster, remote, time.Now())
		return json.NewEncoder(out).Encode(map[string]string{"from": p.From, "to": p.To, "via": via})
	}
	return json.NewEncoder(out).Encode(observedPath{p, ed25519.Sign(key, p.message())})
}
