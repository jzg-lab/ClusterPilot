package mesh

import (
	"crypto/ed25519"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"slices"
	"strings"
	"time"
)

// A catalog names a closed set of resources. A report about availability
// cannot add a resource or authorize a provider on its own.
type Catalog struct {
	Generation uint64            `json:"generation"`
	Domains    map[string]string `json:"domains"`
	Items      []Resource        `json:"items"`
	Topology   string            `json:"topology,omitempty"`
}
type Resource struct {
	ID       string   `json:"id"`
	Kind     string   `json:"kind"` // named, project, replica, service
	Owner    string   `json:"owner"`
	Revision string   `json:"revision"`
	Allowed  []string `json:"allowed"`
}

func (c Catalog) Fingerprint() string {
	raw, _ := json.Marshal(c)
	sum := sha256.Sum256(raw)
	return hex.EncodeToString(sum[:])
}
func label(s string) bool {
	if len(s) == 0 || len(s) > 48 {
		return false
	}
	for _, v := range s {
		if !(v >= '0' && v <= '9' || v >= 'a' && v <= 'z' || v >= 'A' && v <= 'Z' || v == '-' || v == '_') {
			return false
		}
	}
	return true
}
func checksum(s string) bool {
	if len(s) != 64 || strings.ToLower(s) != s {
		return false
	}
	_, err := hex.DecodeString(s)
	return err == nil
}
func (c Catalog) Valid() bool {
	return c.ValidFor(pilot)
}
func (c Catalog) ValidFor(t Topology) bool {
	if c.Topology != t.binding || len(t.members) == 0 || c.Generation == 0 || c.Generation > MaxRevision ||
		len(c.Domains) != len(t.members) || c.Items == nil || len(c.Items) > 64 {
		return false
	}
	for _, n := range t.members {
		if !label(c.Domains[n]) || t.Domain(n) != "" && t.Domain(n) != c.Domains[n] {
			return false
		}
	}
	seen := map[string]bool{}
	for _, v := range c.Items {
		if !label(v.ID) || seen[v.ID] || !t.Member(v.Owner) || v.Allowed == nil {
			return false
		}
		seen[v.ID] = true
		switch v.Kind {
		case "named", "project":
			if len(v.Allowed) > 0 || v.Revision != "" {
				return false
			}
		case "replica", "service":
			if !checksum(v.Revision) {
				return false
			}
		default:
			return false
		}
		for i, n := range v.Allowed {
			if !t.Member(n) || n == v.Owner || slices.Contains(v.Allowed[:i], n) {
				return false
			}
		}
	}
	return true
}

// Attestations come only from the local administration channel. The
// observation time is never refreshed when the same snapshot is re-read.
type Inventory struct {
	Node      string            `json:"node"`
	Catalog   string            `json:"catalog"`
	Observed  int64             `json:"observedAtMs"`
	Draining  bool              `json:"draining"`
	FreeSlots int               `json:"freeSlots"`
	Accepted  []string          `json:"accepted"`
	Unsettled []string          `json:"unsettled"`
	Verified  map[string]string `json:"verified"`
	Handoff   *Handoff          `json:"handoff,omitempty"`
}
type Witness struct {
	Inventory Inventory `json:"inventory"`
	Signature []byte    `json:"signature"`
}

func (v Inventory) valid(t Topology, now time.Time) bool {
	if !t.Member(v.Node) || !checksum(v.Catalog) || v.Observed > now.UnixMilli() || v.Observed <= now.Add(-Fresh).UnixMilli() ||
		v.FreeSlots < 0 || v.FreeSlots > 64 || v.Accepted == nil || v.Unsettled == nil || v.Verified == nil ||
		len(v.Accepted)+len(v.Unsettled) > 64 || len(v.Verified) > 64 {
		return false
	}
	if v.Handoff != nil && !v.Handoff.valid(t, v) {
		return false
	}
	seen := map[string]bool{}
	for _, group := range [][]string{v.Accepted, v.Unsettled} {
		for _, id := range group {
			if !label(id) || seen[id] {
				return false
			}
			seen[id] = true
		}
	}
	for id, digest := range v.Verified {
		if !label(id) || !checksum(digest) {
			return false
		}
	}
	return true
}
func (v Inventory) message() []byte {
	b, _ := json.Marshal(v)
	return append([]byte("clusterpilot exit inventory v1\x00"), b...)
}
func (v Inventory) Sign(node string, key ed25519.PrivateKey, now time.Time) (Witness, bool) {
	return v.SignFor(pilot, node, key, now)
}
func (v Inventory) SignFor(t Topology, node string, key ed25519.PrivateKey, now time.Time) (Witness, bool) {
	if node != v.Node || !v.valid(t, now) || len(key) != ed25519.PrivateKeySize {
		return Witness{}, false
	}
	return Witness{v, ed25519.Sign(key, v.message())}, true
}
func (w Witness) Verify(node, catalog string, key ed25519.PublicKey, now time.Time) bool {
	return w.VerifyFor(pilot, node, catalog, key, now)
}
func (w Witness) VerifyFor(t Topology, node, catalog string, key ed25519.PublicKey, now time.Time) bool {
	v := w.Inventory
	return v.Node == node && v.Catalog == catalog && len(key) == ed25519.PublicKeySize &&
		v.valid(t, now) && ed25519.Verify(key, v.message(), w.Signature)
}

type Outcome struct {
	ID        string `json:"id"`
	Owner     string `json:"owner"`
	Reason    string `json:"reason"`
	Alternate string `json:"alternate,omitempty"`
}

// Assign only explicitly approved and independently verified substitutes.
// Match all draining owners together so a slot is consumed at most once.
// This function is read-only. A positive simulation is not a reservation.
func (c Catalog) Simulate(remove string, observations map[string]Inventory) []Outcome {
	retiring := map[string]bool{remove: true}
	for node, x := range observations {
		if x.Draining && (x.Handoff == nil || x.Handoff.Stage != "reserved") {
			retiring[node] = true
		}
	}
	out := []Outcome{}
	candidates := map[int][]string{}
	// One provider can offer several free slots. Reassign earlier, flexible
	// workloads if a later one has only one choice.
	used := map[string][]int{}
	for _, item := range c.Items {
		if !retiring[item.Owner] {
			continue
		}
		i := len(out)
		out = append(out, Outcome{ID: item.ID, Owner: item.Owner})
		x := &out[i]
		if item.Kind == "project" {
			// A known checkout by name does not establish a second copy
			// or cover dirty and untracked work.
			x.Reason = "project_copy_unverified"
			continue
		}
		if item.Kind == "named" {
			x.Reason = "named_endpoint_lost"
			continue
		}
		owner, ok := observations[item.Owner]
		if to, confirmed := c.handedOff(item, owner, observations); confirmed && !retiring[to] {
			x.Reason = "handoff_confirmed"
			x.Alternate = to
			continue
		}
		if !ok || owner.Verified[item.ID] != item.Revision {
			x.Reason = "owner_unconfirmed"
			continue
		}
		x.Reason = "no_approved_provider"
		if item.Kind == "replica" {
			x.Reason = "no_independent_copy"
		}
		for _, target := range item.Allowed {
			if retiring[target] || c.Domains[target] == c.Domains[item.Owner] {
				continue
			}
			standby, ok := observations[target]
			if !ok {
				x.Reason = "provider_unconfirmed"
				continue
			}
			if standby.Verified[item.ID] != item.Revision {
				continue
			}
			if item.Kind == "replica" {
				x.Reason = "copy_verified"
				x.Alternate = target
				break
			}
			candidates[i] = append(candidates[i], target)
		}
	}
	var assign func(int, map[string]bool) bool
	assign = func(i int, visited map[string]bool) bool {
		for _, provider := range candidates[i] {
			if visited[provider] {
				continue
			}
			visited[provider] = true
			if len(used[provider]) < observations[provider].FreeSlots {
				used[provider] = append(used[provider], i)
				return true
			}
			for j, other := range used[provider] {
				if assign(other, visited) {
					used[provider][j] = i
					return true
				}
			}
		}
		return false
	}
	for i := range out {
		if len(candidates[i]) > 0 {
			out[i].Reason = "capacity_exhausted"
			assign(i, map[string]bool{})
		}
	}
	for provider, ids := range used {
		for _, i := range ids {
			out[i].Alternate = provider
			out[i].Reason = "replacement_candidate"
		}
	}
	return out
}
