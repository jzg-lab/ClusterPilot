package main

import (
	"clusterpilot/web/mesh"
	"crypto/ed25519"
	"encoding/hex"
	"fmt"
	"io"
	"os"
	"time"
)

// One-way local input. Only B's restricted helper has access to the
// admission store. The HTTPS agent reads a short-lived public commitment.
func admissionProof(now time.Time) string {
	const path = "/run/clusterpilot-admission-source/commitment"
	fi, err := os.Lstat(path)
	if os.IsNotExist(err) {
		return ""
	}
	if err != nil || !fi.Mode().IsRegular() || fi.Mode().Perm()&0022 != 0 || fi.Size() != 64 || now.Before(fi.ModTime()) || now.Sub(fi.ModTime()) >= 45*time.Second {
		return "unconfirmed"
	}
	raw, err := os.ReadFile(path)
	if err != nil || len(raw) != 64 {
		return "unconfirmed"
	}
	digest, err := hex.DecodeString(string(raw))
	if err != nil || hex.EncodeToString(digest) != string(raw) {
		return "unconfirmed"
	}
	return string(raw)
}

// Revalidate independently of the web's receipt. The signer treats missing,
// expired or changed evidence as ineligible for renewal. A replay cannot
// extend a publication beyond the time bound to B's own signature.
func verifyAdmission(raw []byte, key ed25519.PublicKey, now time.Time) (string, int64, error) {
	var packet mesh.Packet
	if mesh.Decode(raw, &packet) != nil || packet.Report.Node != mesh.Pilot().AdmissionSource() || len(packet.Report.Boot) != 24 || packet.Report.Admission == "" ||
		!packet.Valid(packet.Report.Boot, key, now) {
		return "", 0, unavailable
	}
	return packet.Report.Admission, packet.Report.At / 1000, nil
}

func proof() error {
	var keys map[string]ed25519.PublicKey
	public, err := os.ReadFile("/etc/clusterpilot/links-registry.json")
	if err != nil || mesh.Decode(public, &keys) != nil {
		return unavailable
	}
	payload, err := io.ReadAll(io.LimitReader(os.Stdin, 8193))
	if err != nil {
		return unavailable
	}
	digest, at, err := verifyAdmission(payload, keys[mesh.Pilot().AdmissionSource()], time.Now())
	if err != nil {
		return unavailable
	}
	fmt.Println(digest, at)
	return nil
}
