package main

import (
	"clusterpilot/web/mesh"
	"encoding/json"
	"io"
	"net"
	"os"
	"time"
)

const (
	localSocket = "/run/clusterpilot-link-local/observe.sock"
	observerDir = "/run/clusterpilot-links"
)

// The root-side helper has loopback egress only. It accepts a complete contact
// order, never a CLI argument or endpoint. The caller must be the service UID.
func localReply(conn net.Conn, c local, cli rpc) {
	defer conn.Close()
	conn.SetDeadline(time.Now().Add(time.Second))
	data, err := io.ReadAll(io.LimitReader(conn, 256))
	var p mesh.Policy
	if err != nil || mesh.Decode(data, &p) != nil || !p.Valid() {
		return
	}
	conn.SetDeadline(time.Now().Add(18 * time.Second))
	_ = json.NewEncoder(conn).Encode(observe(c.Node, p, c.contacts(), addresses, cli, true))
}

func serveLocal(c local, cli rpc) error {
	if os.Geteuid() != 0 {
		return unavailable
	}
	if fi, e := os.Lstat(localSocket); e == nil {
		if fi.Mode()&os.ModeSocket == 0 {
			return unavailable
		}
		if err := os.Remove(localSocket); err != nil {
			return err
		}
	}
	listener, err := net.ListenUnix("unix", &net.UnixAddr{Name: localSocket, Net: "unix"})
	if err != nil {
		return err
	}
	defer listener.Close()
	// Only the runtime UID can pass peer authentication, before any bytes
	// are read or commands run. The root-owned socket directory is immutable
	// to other local users. The dynamic UID can change across restarts.
	if err := os.Chmod(localSocket, 0666); err != nil {
		return err
	}
	for {
		conn, err := listener.AcceptUnix()
		if err != nil {
			return err
		}
		if !authorizedObserver(conn) {
			conn.Close()
			continue
		}
		localReply(conn, c, cli)
	}
}

func localObservation(c local, p mesh.Policy) (mesh.Report, bool) {
	conn, err := net.DialTimeout("unix", localSocket, time.Second)
	if err != nil {
		return mesh.Report{}, false
	}
	defer conn.Close()
	conn.SetDeadline(time.Now().Add(18 * time.Second))
	if json.NewEncoder(conn).Encode(p) != nil || conn.(*net.UnixConn).CloseWrite() != nil {
		return mesh.Report{}, false
	}
	raw, err := io.ReadAll(io.LimitReader(conn, 2048))
	var r mesh.Report
	if err != nil || mesh.Decode(raw, &r) != nil || r.Policy != p || r.Node != c.Node {
		return mesh.Report{}, false
	}
	return r, true
}
