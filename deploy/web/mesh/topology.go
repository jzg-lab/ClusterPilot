package mesh

import (
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"maps"
	"slices"
	"strings"
)

// A deployment describes provisioned hosts. It does not carry addresses,
// credentials or service permissions. Only members can report resource state.
type Host struct {
	Incarnation uint64 `json:"incarnation"`
	Kind        string `json:"kind"` // member, relay (forwarding only), retired
	Domain      string `json:"domain,omitempty"`
}

type Deployment struct {
	Generation      uint64          `json:"generation"`
	Controller      string          `json:"controller"`
	Contacts        [2]string       `json:"contacts"`
	AdmissionSource string          `json:"admissionSource"`
	PublisherRelay  string          `json:"publisherRelay"`
	Hosts           map[string]Host `json:"hosts"`
}

// Topology is a validated, immutable view. A report cannot declare membership.
type Topology struct {
	config  Deployment
	members []string
	binding string
}

func NewTopology(d Deployment) (Topology, error) {
	bad := errors.New("invalid network deployment")
	if d.Generation == 0 || d.Generation > MaxRevision || d.Contacts[0] == d.Contacts[1] ||
		d.Controller == d.AdmissionSource || !slices.Contains(d.Contacts[:], d.PublisherRelay) {
		return Topology{}, bad
	}
	d.Hosts = maps.Clone(d.Hosts)
	t := Topology{config: d}
	seen := map[string]bool{"direct": true, "absent": true, "unknown": true, "catalog": true}
	for id, host := range d.Hosts {
		name := strings.ToLower(id)
		if !label(id) || seen[name] || strings.HasPrefix(name, "physical-") ||
			host.Incarnation == 0 || host.Incarnation > MaxRevision ||
			(host.Domain != "" && !label(host.Domain)) {
			return Topology{}, bad
		}
		seen[name] = true
		switch host.Kind {
		case "member":
			t.members = append(t.members, id)
		case "relay", "retired":
		default:
			return Topology{}, bad
		}
	}
	if !t.Member(d.Controller) || !t.Member(d.AdmissionSource) {
		return Topology{}, bad
	}
	for _, id := range d.Contacts {
		if !t.Member(id) && !t.RelayOnly(id) {
			return Topology{}, bad
		}
	}
	slices.Sort(t.members)
	data, err := json.Marshal(d)
	if err != nil {
		return Topology{}, err
	}
	digest := sha256.Sum256(data)
	t.binding = hex.EncodeToString(digest[:])
	return t, nil
}

// MayFollow checks ordering after an independently approved deployment is
// loaded. It never signs the deployment or transfers the old host's rights.
func (t Topology) MayFollow(old Topology) bool {
	if old.config.Generation == 0 || t.config.Generation < old.config.Generation ||
		t.Controller() != old.Controller() || t.binding == "" {
		return false
	}
	if t.config.Generation == old.config.Generation {
		return t.binding == old.binding
	}
	for id, previous := range old.config.Hosts {
		next, found := t.config.Hosts[id]
		if !found || next.Incarnation < previous.Incarnation ||
			(previous.Kind != next.Kind && next.Kind != "retired" && next.Incarnation == previous.Incarnation) {
			return false
		}
	}
	return true
}

func (t Topology) Members() []string        { return slices.Clone(t.members) }
func (t Topology) Member(id string) bool    { return t.config.Hosts[id].Kind == "member" }
func (t Topology) RelayOnly(id string) bool { return t.config.Hosts[id].Kind == "relay" }
func (t Topology) Domain(id string) string  { return t.config.Hosts[id].Domain }
func (t Topology) Contacts() [2]string      { return t.config.Contacts }
func (t Topology) Controller() string       { return t.config.Controller }
func (t Topology) AdmissionSource() string  { return t.config.AdmissionSource }
func (t Topology) PublisherRelay() string   { return t.config.PublisherRelay }
func (t Topology) Binding() string          { return t.binding }
func (t Topology) IsPilot() bool            { return t.config.Generation != 0 && t.binding == "" }

func (t Topology) Alternate(id string) string {
	for i, contact := range t.config.Contacts {
		if id == contact {
			return t.config.Contacts[1-i]
		}
	}
	return ""
}

func (t Topology) Initial() Policy {
	return Policy{Revision: 1, Primary: t.config.Contacts[0], Standby: t.config.Contacts[1], Topology: t.binding}
}
func (t Topology) Allows(p Policy) bool {
	return t.config.Generation > 0 && p.Revision > 0 && p.Revision <= MaxRevision &&
		p.Topology == t.binding && p.Standby != "" && t.Alternate(p.Primary) == p.Standby
}

// Only the existing deployment can produce or accept the unbound v1 format.
// The gateway never takes a deployment from an observation or browser request.
var pilot = func() Topology {
	t, err := NewTopology(Deployment{
		Generation: 1, Controller: "A", Contacts: [2]string{"B", "D"},
		AdmissionSource: "B", PublisherRelay: "D",
		Hosts: map[string]Host{
			"A": {Incarnation: 1, Kind: "member"}, "B": {Incarnation: 1, Kind: "member"},
			"C": {Incarnation: 1, Kind: "member"}, "Mac": {Incarnation: 1, Kind: "member"},
			"D": {Incarnation: 1, Kind: "relay"},
		},
	})
	if err != nil {
		panic(err)
	}
	t.binding = ""
	return t
}()

func Pilot() Topology { return pilot }
