//go:build !linux

package main

import "net"

// No privileged helper on personal devices.
func authorizedObserver(*net.UnixConn) bool { return false }
