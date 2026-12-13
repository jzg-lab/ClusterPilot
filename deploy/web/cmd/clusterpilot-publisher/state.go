package main

import (
	"bytes"
	"crypto/ecdh"
	"crypto/ed25519"
	"crypto/rand"
	"encoding/base64"
	"encoding/json"
	"io"
	"os"
	"path/filepath"
	"time"

	"clusterpilot/web/internal/admission"
	"clusterpilot/web/mesh"
)

type identity struct {
	code, id string
	signer   ed25519.PrivateKey
	receiver *ecdh.PrivateKey
}

func credentials(seed []byte) (identity, bool) {
	if len(seed) != 64 {
		return identity{}, false
	}
	signer := ed25519.NewKeyFromSeed(seed[:32])
	receiver, err := ecdh.X25519().NewPrivateKey(seed[32:])
	if err != nil {
		return identity{}, false
	}
	combined := append(signer.Public().(ed25519.PublicKey), receiver.PublicKey().Bytes()...)
	code := mesh.PublisherCodePrefix + base64.RawURLEncoding.EncodeToString(combined)
	_, _, id := mesh.PublisherKeys(code)
	return identity{code, id, signer, receiver}, id != ""
}

// This record is only serialized to the dedicated local Keychain item.
type localRole struct {
	Assignment admission.Assignment `json:"assignment"`
	Local      []byte               `json:"local"`
}

// The private directory contains only authenticated decisions and public
// membership data. An offline start never reconstructs a lost decision.
type decision struct {
	ID         string `json:"id"`
	Revision   uint64 `json:"revision"`
	Action     string `json:"action"`
	Generation uint64 `json:"generation"`
	Hash       string `json:"hash"`
}
type signedDecision struct {
	Decision  decision `json:"decision"`
	Signature []byte   `json:"signature"`
}

func (d decision) message() []byte {
	raw, _ := json.Marshal(d)
	return append([]byte("clusterpilot/publisher/local/v1\x00"), raw...)
}
func atomic(path string, b []byte) bool {
	dir, e := os.Open(filepath.Dir(path))
	if e != nil {
		return false
	}
	defer dir.Close()
	f, e := os.CreateTemp(dir.Name(), ".change-")
	if e != nil {
		return false
	}
	defer os.Remove(f.Name())
	defer f.Close()
	if _, e = f.Write(b); e != nil || f.Sync() != nil || f.Close() != nil {
		return false
	}
	return os.Rename(f.Name(), path) == nil && dir.Sync() == nil
}
func small(path string) []byte {
	fi, e := os.Lstat(path)
	if e != nil || !fi.Mode().IsRegular() || fi.Mode().Perm()&0077 != 0 || fi.Size() > 8192 {
		return nil
	}
	b, e := os.ReadFile(path)
	if e != nil {
		return nil
	}
	return b
}
func (d decision) save(dir string, key ed25519.PrivateKey) bool {
	raw, _ := json.Marshal(signedDecision{d, ed25519.Sign(key, d.message())})
	return atomic(filepath.Join(dir, "decision.json"), raw)
}
func (i identity) load(dir string) (decision, bool) {
	var v signedDecision
	if mesh.Decode(small(filepath.Join(dir, "decision.json")), &v) != nil {
		return decision{}, false
	}
	d := v.Decision
	if d.ID != i.id || d.Revision < 3 || d.Revision > mesh.MaxRevision || !ed25519.Verify(i.signer.Public().(ed25519.PublicKey), d.message(), v.Signature) {
		return decision{}, false
	}
	switch d.Action {
	case "retired", "pending", "blocked", "paused":
	case "enabled":
		if d.Generation == 0 || len(d.Hash) != 64 {
			return decision{}, false
		}
	default:
		return decision{}, false
	}
	return d, true
}
func (i identity) importRole(dir string, input io.Reader) bool {
	if _, e := os.Lstat(filepath.Join(dir, "decision.json")); !os.IsNotExist(e) {
		return false
	}
	body, e := io.ReadAll(io.LimitReader(input, 2049))
	if e != nil {
		return false
	}
	a, ok := admission.Open(body, i.receiver, i.code, time.Now())
	if !ok {
		return false
	}
	local := make([]byte, 32)
	rand.Read(local)
	raw, _ := json.Marshal(localRole{a, local})
	defer clear(raw)
	if !storeItem(networkRole, raw) {
		return false
	}
	if !bytes.Equal(raw, readItem(networkRole)) || !(decision{ID: i.id, Revision: a.Revision, Action: "pending"}).save(dir, i.signer) {
		removeItem(networkRole)
		return false
	}
	return true
}

// Never replace a more recent owner decision with an old reply. A transient
// outage leaves the signed lease alone. A block requires a newer publication.
func (d decision) next(v mesh.PublisherReply, a admission.Assignment, now time.Time) (decision, bool) {
	if d.ID == "" || v.ID != d.ID || v.Revision < d.Revision || v.Revision > mesh.MaxRevision || d.Action == "retired" ||
		v.Action != "enabled" && len(v.Publication) != 0 {
		return d, false
	}
	next := d
	next.Revision = v.Revision
	next.Action = v.Action
	switch v.Action {
	case "paused", "retired":
		if v.Revision == d.Revision && v.Action != d.Action {
			return d, false
		}
	case "blocked":
		if d.Action == "paused" && v.Revision == d.Revision {
			return d, false
		}
	case "enabled":
		if d.Action == "paused" && v.Revision == d.Revision {
			return d, false
		}
		record, ok := admission.Parse(v.Publication)
		if !ok || record.Policy.Network != a.Network || !record.Verify(a.Pin, now) || a.ID != d.ID {
			return d, false
		}
		next.Generation = record.Policy.Version
		next.Hash = mesh.PublicationHash(v.Publication)
		if next.Generation < d.Generation || next.Generation == d.Generation && (d.Hash != next.Hash || d.Action == "blocked") {
			return d, false
		}
	default:
		return d, false
	}
	return next, true
}
