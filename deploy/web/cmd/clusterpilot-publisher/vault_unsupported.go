//go:build !darwin || !cgo

package main

// Other builds run portable protocol tests only. Never fall back to plaintext.
func access(slot, op int, b []byte) (int, bool) { return 0, false }
