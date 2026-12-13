package main

import (
	"bytes"
	"crypto/rand"
)

const (
	registration = 1
	networkRole  = 2
	selfTest     = 3
)

func storeItem(slot int, b []byte) bool { _, ok := access(slot, 1, b); return ok }
func readItem(slot int) []byte {
	b := make([]byte, 8192)
	n, ok := access(slot, 2, b)
	if !ok {
		return nil
	}
	return b[:n]
}
func removeItem(slot int) bool { _, ok := access(slot, 3, []byte{0}); return ok }
func probeVault() bool {
	v := make([]byte, 32)
	rand.Read(v)
	if !storeItem(selfTest, v) {
		return false
	}
	match := bytes.Equal(v, readItem(selfTest))
	return removeItem(selfTest) && match
}
