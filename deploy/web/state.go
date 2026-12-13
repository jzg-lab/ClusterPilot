package main

import (
	"bytes"
	"crypto/rand"
	"encoding/base64"
	"encoding/json"
	"errors"
	"os"
	"path/filepath"
	"slices"
	"time"

	"github.com/go-webauthn/webauthn/webauthn"
)

const (
	maxBrowsers  = 32
	maxKeys      = 12
	stateVersion = 1
)

func randomBytes(size int) []byte {
	b := make([]byte, size)
	rand.Read(b)
	return b
}
func randomID(size int) string {
	return base64.RawURLEncoding.EncodeToString(randomBytes(size))
}

// Public management IDs are random and independent of both cookie digests and
// WebAuthn credential IDs. Only these summaries may be returned by /auth/access.
type entry struct {
	ID      string    `json:"id"`
	Name    string    `json:"name"`
	Alias   string    `json:"alias,omitempty"`
	Created time.Time `json:"created"`
}
type browser struct {
	entry
	Until    time.Time `json:"until"`
	Remember bool      `json:"remember"`
	Key      string    `json:"key,omitempty"`
	Digest   hash      `json:"digest"`
	// Recent owner verification is intentionally discarded across restarts.
	verifiedUntil time.Time
}
type passkey struct {
	entry
	Credential webauthn.Credential `json:"credential"`
}
type ownerState struct {
	Version  int       `json:"version"`
	Handle   []byte    `json:"handle"`
	Keys     []passkey `json:"keys"`
	Browsers []browser `json:"browsers"`
}

func (o *ownerState) WebAuthnID() []byte          { return o.Handle }
func (o *ownerState) WebAuthnName() string        { return "ClusterPilot" }
func (o *ownerState) WebAuthnDisplayName() string { return "ClusterPilot 所有者" }
func (o *ownerState) WebAuthnCredentials() []webauthn.Credential {
	credentials := make([]webauthn.Credential, len(o.Keys))
	for i, k := range o.Keys {
		credentials[i] = k.Credential
	}
	return credentials
}
func (o *ownerState) credentialIndex(id []byte) int {
	return slices.IndexFunc(o.Keys, func(k passkey) bool { return bytes.Equal(k.Credential.ID, id) })
}

func (o ownerState) active(now time.Time) ownerState {
	o.Browsers = slices.DeleteFunc(slices.Clone(o.Browsers), func(b browser) bool { return !now.Before(b.Until) })
	o.Keys = slices.Clone(o.Keys)
	return o
}

func (o ownerState) check() error {
	invalid := errors.New("invalid web owner state")
	if o.Version != stateVersion || len(o.Handle) != 32 || len(o.Browsers) > maxBrowsers || len(o.Keys) > maxKeys {
		return invalid
	}
	entries := make(map[string]bool)
	keys := make(map[string]bool)
	for i, k := range o.Keys {
		if len(k.ID) != 22 || entries[k.ID] || len(k.Credential.ID) == 0 || len(k.Credential.PublicKey) == 0 ||
			o.credentialIndex(k.Credential.ID) != i {
			return invalid
		}
		keys[k.ID] = true
		entries[k.ID] = true
	}
	hashes := make(map[hash]bool)
	for _, b := range o.Browsers {
		if len(b.ID) != 22 || entries[b.ID] || !b.Remember || b.Digest == (hash{}) || hashes[b.Digest] ||
			b.Created.IsZero() || !b.Created.Add(trustLifetime).Equal(b.Until) || (b.Key != "" && !keys[b.Key]) {
			return invalid
		}
		entries[b.ID] = true
		hashes[b.Digest] = true
	}
	return nil
}

// Called once before any listeners start. Missing storage cannot grant someone
// first-user privileges. Initial registration still requires the Mac owner.
func (s *sessions) openState(path string) error {
	s.path = path
	info, err := os.Lstat(path)
	if errors.Is(err, os.ErrNotExist) {
		return s.commit(s.state)
	}
	if err != nil {
		return err
	}
	if !info.Mode().IsRegular() || info.Mode().Perm()&0077 != 0 || info.Size() > 2<<20 {
		return errors.New("invalid web owner state file or permissions")
	}
	raw, err := os.ReadFile(path)
	if err != nil {
		return err
	}
	var state ownerState
	if json.Unmarshal(raw, &state) != nil || state.check() != nil {
		return errors.New("cannot load web owner state")
	}
	s.state = state.active(time.Now())
	return nil
}

// Hold s.mu, prepare changes on a separate copy, and publish only after an
// atomic write. A failed write must never return a new login or report logout.
func (s *sessions) commit(next ownerState) error {
	if s.path != "" {
		disk := next
		disk.Browsers = slices.DeleteFunc(slices.Clone(next.Browsers), func(b browser) bool { return !b.Remember })
		if err := disk.check(); err != nil {
			return err
		}
		raw, err := json.Marshal(disk)
		if err != nil {
			return err
		}
		if len(raw) > 2<<20 {
			return errors.New("owner state too large")
		}
		if err = writePrivate(s.path, raw); err != nil {
			return err
		}
	}
	s.state = next
	return nil
}

func writePrivate(path string, raw []byte) error {
	dir, err := os.Open(filepath.Dir(path))
	if err != nil {
		return err
	}
	defer dir.Close()
	f, err := os.CreateTemp(dir.Name(), ".owner-*")
	if err != nil {
		return err
	}
	defer os.Remove(f.Name())
	if _, err = f.Write(raw); err == nil {
		err = f.Sync()
	}
	if closeErr := f.Close(); err == nil {
		err = closeErr
	}
	if err != nil {
		return err
	}
	if err = os.Rename(f.Name(), path); err != nil {
		return err
	}
	return dir.Sync()
}
