// Package mesh carries only contact IDs and recent observations. No peer
// address, transport credential or grant can be submitted through this protocol.
package mesh

import (
	"bytes"
	"crypto/ed25519"
	"encoding/hex"
	"encoding/json"
	"errors"
	"time"
)

const (
	Endpoint    = "/links/v1/report"
	Challenge   = "/links/v1/challenge"
	Fresh       = 75 * time.Second
	MaxAge      = 20 * time.Second
	MaxRevision = 1<<53 - 1
)

func Member(id string) bool { return pilot.Member(id) }

type Policy struct {
	Revision uint64 `json:"revision"`
	Primary  string `json:"primary"`
	Standby  string `json:"standby"`
	Topology string `json:"topology,omitempty"`
}

func Initial() Policy { return pilot.Initial() }

// v1 contains exactly two independently provisioned contacts. Never interpret
// an ID from the control plane as a URL, CLI argument, path or role change.
func (p Policy) Valid() bool {
	return pilot.Allows(p)
}
func (p Policy) Accept(next Policy) bool {
	return next.Valid() && (next.Revision > p.Revision || next == p)
}

type Report struct {
	Node   string `json:"node"`
	Boot   string `json:"boot"`
	At     int64  `json:"atMs"`
	Policy Policy `json:"policy"`
	// Links show connector state, independent of route selection.
	Links map[string]string `json:"links"`
	Paths map[string]string `json:"paths"`
	// Optional B-local comparison of the original public admission set.
	// No member identifiers, keys or grants are transmitted.
	Admission string `json:"admission,omitempty"`
}
type Packet struct {
	Report    Report `json:"report"`
	Signature []byte `json:"signature"`
}

func (r Report) bytes() []byte {
	raw, _ := json.Marshal(r)
	return append([]byte("clusterpilot links/v1 report\x00"), raw...)
}
func (r Report) Sign(key ed25519.PrivateKey) Packet { return Packet{r, ed25519.Sign(key, r.bytes())} }

func (p Packet) Valid(boot string, key ed25519.PublicKey, now time.Time) bool {
	return pilot.Verify(p, boot, key, now)
}

func (t Topology) Verify(p Packet, boot string, key ed25519.PublicKey, now time.Time) bool {
	r := p.Report
	if len(key) != ed25519.PublicKeySize || len(p.Signature) != ed25519.SignatureSize ||
		!t.Member(r.Node) || r.Boot != boot || !t.Allows(r.Policy) ||
		r.At < now.Add(-MaxAge).UnixMilli() || r.At > now.Add(5*time.Second).UnixMilli() ||
		len(r.Links) != len(t.config.Contacts) || len(r.Paths) != len(t.members)-1 {
		return false
	}
	if r.Admission != "" {
		if r.Node != t.AdmissionSource() {
			return false
		}
		if r.Admission != "unconfirmed" {
			raw, err := hex.DecodeString(r.Admission)
			if err != nil || len(raw) != 32 || hex.EncodeToString(raw) != r.Admission {
				return false
			}
		}
	}
	for _, id := range t.config.Contacts {
		state := r.Links[id]
		if id == r.Node {
			if state != "self" {
				return false
			}
		} else if state != "up" && state != "down" && state != "missing" && state != "unknown" {
			return false
		}
	}
	for _, id := range t.members {
		if id == r.Node {
			continue
		}
		switch r.Paths[id] {
		case "direct", "unknown", "absent":
		default:
			via := r.Paths[id]
			if t.Alternate(via) == "" || via == id || via == r.Node || r.Links[via] != "up" {
				return false
			}
		}
	}
	return ed25519.Verify(key, r.bytes(), p.Signature)
}

// Both peers emit the same bounded, canonical JSON. Reject aliases, duplicate
// keys, unknown options, missing fields and a second JSON document.
func Decode(data []byte, dst any) error {
	return decode(data, dst, 8192)
}

func DecodeRoster(data []byte, dst any) error {
	return decode(data, dst, RosterLimit)
}

func decode(data []byte, dst any, limit int) error {
	if len(data) <= limit && json.Unmarshal(data, dst) == nil {
		if b, err := json.Marshal(dst); err == nil && bytes.Equal(b, bytes.TrimSpace(data)) {
			return nil
		}
	}
	return errors.New("unexpected links message")
}
