package main

import (
	"bytes"
	"encoding/json"
	"os"
	"testing"
)

func TestMemberKeyStaysLocal(t *testing.T) {
	dir := t.TempDir()
	t.Chdir(dir)
	if err := os.Chmod(".", 0700); err != nil {
		t.Fatal(err)
	}
	var first, current bytes.Buffer
	if memberKey(false, &first) == nil || memberKey(true, &first) != nil {
		t.Fatal("unexpected initialization")
	}
	secret, err := readPrivate("member.credential")
	if err != nil || len(secret) != 44 || bytes.Contains(first.Bytes(), secret) {
		t.Fatal("unexpected key exposure")
	}
	var public map[string][]byte
	if json.Unmarshal(first.Bytes(), &public) != nil || len(public) != 1 || len(public["pubkey"]) != 32 {
		t.Fatal("public key missing")
	}
	if memberKey(true, &current) == nil || current.Len() != 0 || memberKey(false, &current) != nil || current.String() != first.String() {
		t.Fatal("overwrote identity")
	}
	if os.Chmod("member.credential", 0644) != nil || memberKey(false, &current) == nil {
		t.Fatal("accepted non-private key")
	}
	if os.Chmod(".", 0755) != nil || memberKey(true, &current) == nil {
		t.Fatal("accepted non-private directory")
	}
}
