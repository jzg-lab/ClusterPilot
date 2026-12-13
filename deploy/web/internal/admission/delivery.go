package admission

import (
	"bytes"
	"crypto/aes"
	"crypto/cipher"
	"crypto/ecdh"
	"crypto/hkdf"
	"crypto/rand"
	"crypto/sha256"
	"encoding/json"
	"net/netip"
	"strings"
	"time"

	"clusterpilot/web/mesh"
)

// Only for an explicitly authenticated A-to-device provisioning pipe. This
// envelope binds the recipient and prevents accidental plaintext handling.
// Sender authentication relies on the verified management transport.
type Assignment struct {
	Relay     string `json:"relay"`
	ID        string `json:"id"`
	Revision  uint64 `json:"revision"`
	Network   string `json:"network"`
	Authority string `json:"authority"`
	Pin       []byte `json:"pin"`
	Address   string `json:"address"`
	Issued    int64  `json:"issued"`
}

func (a Assignment) Valid(id string) bool {
	addr, err := netip.ParseAddr(a.Address)
	if err != nil || !addr.Is4() || !addr.IsPrivate() {
		return false
	}
	endpoint, err := netip.ParseAddrPort(a.Relay)
	if err != nil || !endpoint.Addr().Is4() || a.Relay != endpoint.String() {
		return false
	}
	if a.Relay != "127.0.0.1:27462" && (!endpoint.Addr().IsGlobalUnicast() || endpoint.Addr().IsPrivate() || endpoint.Port() != 21776) {
		return false
	}
	slot := addr.As4()[3]
	return id != "" && id == a.ID && a.Revision >= 3 && a.Revision <= mesh.MaxRevision && a.Issued > 0 &&
		slot >= 224 && slot <= 239 && PublicKey(a.Pin) && identifier.MatchString(a.Network) &&
		len(a.Authority) >= 16 && len(a.Authority) <= 512 && strings.IndexFunc(a.Authority, func(r rune) bool { return r < 33 || r > 126 }) < 0
}

func derived(priv *ecdh.PrivateKey, public []byte, code string) cipher.AEAD {
	key, err := ecdh.X25519().NewPublicKey(public)
	if err != nil {
		return nil
	}
	secret, err := priv.ECDH(key)
	if err != nil {
		return nil
	}
	defer clear(secret)
	k, err := hkdf.Key(sha256.New, secret, nil, "clusterpilot/assignment/v1\x00"+code, 32)
	if err != nil {
		return nil
	}
	defer clear(k)
	aesKey, err := aes.NewCipher(k)
	if err != nil {
		return nil
	}
	aead, err := cipher.NewGCMWithRandomNonce(aesKey)
	if err != nil {
		return nil
	}
	return aead
}

func (a Assignment) Seal(code string) []byte {
	_, receiver, id := mesh.PublisherKeys(code)
	if !a.Valid(id) {
		return nil
	}
	ephemeral, err := ecdh.X25519().GenerateKey(rand.Reader)
	if err != nil {
		return nil
	}
	g := derived(ephemeral, receiver, code)
	if g == nil {
		return nil
	}
	raw, _ := json.Marshal(a)
	defer clear(raw)
	return append(ephemeral.PublicKey().Bytes(), g.Seal(nil, nil, raw, []byte(code))...)
}

func Open(packet []byte, priv *ecdh.PrivateKey, code string, now time.Time) (Assignment, bool) {
	_, receiver, id := mesh.PublisherKeys(code)
	if id == "" || len(packet) < 60 || len(packet) > 2048 || priv == nil || !bytes.Equal(receiver, priv.PublicKey().Bytes()) {
		return Assignment{}, false
	}
	g := derived(priv, packet[:32], code)
	if g == nil {
		return Assignment{}, false
	}
	body, err := g.Open(nil, nil, packet[32:], []byte(code))
	defer clear(body)
	var a Assignment
	if err != nil || mesh.Decode(body, &a) != nil || !a.Valid(id) || a.Issued < now.Unix()-120 || a.Issued > now.Unix()+5 {
		return Assignment{}, false
	}
	return a, true
}
