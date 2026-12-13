//go:build darwin && cgo

package main

import (
	"os"
	"testing"
)

func TestIsolatedVault(t *testing.T) {
	if os.Getenv("CP_PUBLISHER_KEYCHAIN_TEST") != "1" {
		t.Skip("requires the logged-in Mac")
	}
	if !probeVault() {
		t.Fatal("local keychain unavailable")
	}
}
