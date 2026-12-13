// Package admission models the public subset signed by clusterpilot-membership.
// Field order is part of the Rust signing format. Never marshal issuer database rows.
package admission

import (
	"bytes"
	"crypto/ed25519"
	"encoding/json"
	"regexp"
	"time"

	"clusterpilot/web/mesh"
)

const MaxBytes = 6000

var identifier = regexp.MustCompile("^[A-Za-z0-9_.-]{1,128}$")

type Member struct {
	ID      string `json:"id"`
	Public  []byte `json:"pubkey"`
	Created int64  `json:"created_at_unix"`
	Expiry  int64  `json:"expiry_unix"`
}
type Policy struct {
	Network string   `json:"network"`
	Version uint64   `json:"version"`
	Issued  int64    `json:"issued_unix"`
	Expires int64    `json:"expires_unix"`
	Members []Member `json:"members"`
}
type Signed struct {
	Policy    Policy `json:"policy"`
	Signature []byte `json:"signature"`
}

func PublicKey(k []byte) bool { return len(k) == 32 && !bytes.Equal(k, make([]byte, 32)) }

// Parse is for the gateway projection. The isolated producer and recipient
// each verify the signature against an independently provisioned pin.
func Parse(raw []byte) (Signed, bool) {
	var record Signed
	if len(raw) > MaxBytes || mesh.Decode(raw, &record) != nil || len(record.Signature) != 64 {
		return Signed{}, false
	}
	p := record.Policy
	if !identifier.MatchString(p.Network) || p.Version == 0 || p.Version > mesh.MaxRevision ||
		p.Issued <= 0 || p.Expires <= p.Issued || p.Expires-p.Issued > 604800 || len(p.Members) == 0 {
		return Signed{}, false
	}
	ids, keys := map[string]bool{}, map[string]bool{}
	for _, m := range p.Members {
		if !identifier.MatchString(m.ID) || !PublicKey(m.Public) || ids[m.ID] || keys[string(m.Public)] ||
			m.Created <= 0 || m.Created > p.Issued || m.Expiry <= p.Issued {
			return Signed{}, false
		}
		ids[m.ID] = true
		keys[string(m.Public)] = true
	}
	return record, true
}

func (r Signed) Verify(pin []byte, now time.Time) bool {
	if !PublicKey(pin) || r.Policy.Issued > now.Unix() || r.Policy.Expires <= now.Unix() {
		return false
	}
	for _, m := range r.Policy.Members {
		if m.Expiry <= now.Unix() {
			return false
		}
	}
	body, _ := json.Marshal(r.Policy)
	return ed25519.Verify(pin, append([]byte("clusterpilot membership v1\x00"), body...), r.Signature)
}
