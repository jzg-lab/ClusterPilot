package main

import (
	"net"
	"os"
	"syscall"
)

func authorizedObserver(conn *net.UnixConn) bool {
	fi, err := os.Lstat(observerDir)
	if err != nil || !fi.IsDir() || fi.Mode().Perm() != 0700 {
		return false
	}
	info, ok := fi.Sys().(*syscall.Stat_t)
	if !ok || info.Uid == 0 || info.Uid == 65534 {
		return false
	}
	raw, err := conn.SyscallConn()
	if err != nil {
		return false
	}
	var allowed bool
	err = raw.Control(func(fd uintptr) {
		cred, err := syscall.GetsockoptUcred(int(fd), syscall.SOL_SOCKET, syscall.SO_PEERCRED)
		allowed = err == nil && cred.Uid == info.Uid && cred.Gid == info.Gid
	})
	return err == nil && allowed
}
