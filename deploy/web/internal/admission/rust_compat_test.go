package admission

import (
	"crypto/ed25519"
	"crypto/sha256"
	"encoding/base64"
	"encoding/json"
	"os"
	"testing"
	"time"
)

// This fixture pins the v1 byte format shared with the deployed Go verifier.
func TestRustMembershipCompatibility(t *testing.T) {
	now := time.Now().Unix()
	seed := sha256.Sum256([]byte("ClusterPilot isolated Rust membership compatibility v1"))
	private := ed25519.NewKeyFromSeed(seed[:])
	public := private.Public().(ed25519.PublicKey)
	policy := Policy{
		Network: "cp-compat-network",
		Version: 1,
		Issued:  now - 1,
		Expires: now + 600,
		Members: []Member{{ID: "compat-member", Public: public, Created: now - 10, Expiry: now + 700}},
	}
	if path := os.Getenv("CP_TEST_EMIT_GO"); path != "" {
		body, err := json.Marshal(policy)
		if err != nil {
			t.Fatal(err)
		}
		signed, err := json.Marshal(Signed{Policy: policy, Signature: ed25519.Sign(private, append([]byte("clusterpilot membership v1\x00"), body...))})
		if err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(path, signed, 0600); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(path+".pin", []byte(base64.StdEncoding.EncodeToString(public)), 0600); err != nil {
			t.Fatal(err)
		}
	}
	if path := os.Getenv("CP_TEST_VERIFY_RUST"); path != "" {
		raw, err := os.ReadFile(path)
		if err != nil {
			t.Fatal(err)
		}
		var record Signed
		if err := json.Unmarshal(raw, &record); err != nil {
			t.Fatal(err)
		}
		pin, err := os.ReadFile(path + ".pin")
		if err != nil {
			t.Fatal(err)
		}
		decoded, err := base64.StdEncoding.DecodeString(string(pin))
		if err != nil || !record.Verify(decoded, time.Now()) {
			t.Fatal("Go verifier rejected the Rust-signed public membership record")
		}
		if _, ok := Parse(raw); !ok {
			t.Fatal("Go parser rejected the Rust-signed public membership record")
		}
	}
}
