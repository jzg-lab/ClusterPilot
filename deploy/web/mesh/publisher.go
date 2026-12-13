package mesh

import (
	"bytes"
	"crypto/ed25519"
	"crypto/sha256"
	"encoding/base64"
	"encoding/hex"
	"encoding/json"
	"strings"
	"time"
)

const PublisherEndpoint = "/links/v1/publisher"
const PublisherFresh = 45 * time.Second
const PublisherCodePrefix = "cpub1-"

func PublisherKeys(code string) (ed25519.PublicKey, []byte, string) {
	if !strings.HasPrefix(code, PublisherCodePrefix) {
		return nil, nil, ""
	}
	body := strings.TrimPrefix(code, PublisherCodePrefix)
	b, err := base64.RawURLEncoding.DecodeString(body)
	if err != nil || len(b) != 64 || base64.RawURLEncoding.EncodeToString(b) != body ||
		bytes.Equal(b[:32], b[32:]) || bytes.Equal(b[:32], make([]byte, 32)) || bytes.Equal(b[32:], make([]byte, 32)) {
		return nil, nil, ""
	}
	id := sha256.Sum256(b)
	return b[:32], b[32:], "F-" + hex.EncodeToString(id[:10])
}

// Each role has a separate reporting key, unrelated to any business identity.
type PublicationReport struct {
	ID         string `json:"id"`
	Boot       string `json:"boot"`
	At         int64  `json:"atMs"`
	Revision   uint64 `json:"revision"`
	State      string `json:"state"`
	Generation uint64 `json:"generation"`
	Digest     string `json:"digest"`
}
type PublisherPacket struct {
	Report    PublicationReport `json:"report"`
	Signature []byte            `json:"signature"`
}

func (m PublicationReport) message() []byte {
	raw, _ := json.Marshal(m)
	return append([]byte("clusterpilot/publisher/report/v1\x00"), raw...)
}
func (m PublicationReport) Sign(priv ed25519.PrivateKey) PublisherPacket {
	return PublisherPacket{m, ed25519.Sign(priv, m.message())}
}
func (p PublisherPacket) Valid(boot string, key ed25519.PublicKey, now time.Time) bool {
	r := p.Report
	if r.Boot != boot || len(r.Boot) != 24 || !strings.HasPrefix(r.ID, "F-") || len(r.ID) != 22 ||
		len(key) != 32 || r.At < now.Add(-MaxAge).UnixMilli() || r.At > now.Add(5*time.Second).UnixMilli() ||
		r.Revision > MaxRevision || r.Generation > MaxRevision || !ed25519.Verify(key, r.message(), p.Signature) {
		return false
	}
	switch r.State {
	case "running", "disconnected":
		return r.Revision > 0 && r.Generation > 0 && checksum(r.Digest)
	case "stopped", "pending", "fault":
		return r.Generation == 0 && r.Digest == ""
	}
	return false
}

type PublisherReply struct {
	ID          string `json:"id"`
	Revision    uint64 `json:"revision"`
	Action      string `json:"action"`
	Publication []byte `json:"publication,omitempty"`
}

func PublicationHash(raw []byte) string {
	v := sha256.Sum256(raw)
	return hex.EncodeToString(v[:])
}
