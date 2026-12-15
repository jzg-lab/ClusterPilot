package main

import (
	"crypto/ecdh"
	"crypto/rand"
	"encoding/base64"
	"encoding/json"
	"io"
	"os"
)

// Only the disposable member's own X25519 private key is written here. It
// never needs a network secret, an issuer database or the authority key.
func memberKey(create bool, out io.Writer) error {
	const file = "member.credential"
	dir, err := os.Open(".")
	if err != nil {
		return unavailable
	}
	defer dir.Close()
	if fi, err := dir.Stat(); err != nil || fi.Mode().Perm()&0077 != 0 {
		return unavailable
	}
	if create {
		key, err := ecdh.X25519().GenerateKey(rand.Reader)
		if err != nil || exclusive(file, []byte(base64.StdEncoding.EncodeToString(key.Bytes()))) != nil || dir.Sync() != nil {
			return unavailable
		}
	}
	encoded, err := readPrivate(file)
	if err != nil {
		return unavailable
	}
	raw, err := base64.StdEncoding.Strict().DecodeString(string(encoded))
	if err != nil || base64.StdEncoding.EncodeToString(raw) != string(encoded) {
		return unavailable
	}
	key, err := ecdh.X25519().NewPrivateKey(raw)
	if err != nil {
		return unavailable
	}
	return json.NewEncoder(out).Encode(struct {
		Public []byte `json:"pubkey"`
	}{key.PublicKey().Bytes()})
}
