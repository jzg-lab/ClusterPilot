package main

import (
	"context"
	"net"
	"net/http"
	"net/netip"
	"os"
	"runtime"
	"strings"
	"sync/atomic"
	"time"

	"clusterpilot/web/mesh"
)

// One loopback socket per enrolled destination. There is no request header,
// URL, proxy protocol, name resolution, or destination selected by clients.
const physicalFile = "physical.json"

var sockets = map[string]string{"B": "127.0.0.1:27461", "D": "127.0.0.1:27462"}
var listening = map[string]*atomic.Bool{"B": {}, "D": {}}

type physicalConfig struct {
	Manager string `json:"manager"`
}

func (p physicalConfig) valid(c local) bool {
	if !c.valid() || c.Node != "Mac" || p.Manager == c.HongKong || p.Manager == c.Turkey {
		return false
	}
	for _, s := range []string{p.Manager, c.HongKong, c.Turkey} {
		a, err := netip.ParseAddr(s)
		if err != nil || !a.Is4() || !a.IsGlobalUnicast() || a.IsPrivate() || a.As4()[0] == 0 ||
			a.As4()[0] >= 240 || netip.MustParsePrefix("100.64.0.0/10").Contains(a) ||
			netip.MustParsePrefix("198.18.0.0/15").Contains(a) {
			return false
		}
	}
	return true
}

// The optional file is provisioned locally, never by an order from the server.
func physicalSetup(c local, serve bool) (bool, error) {
	if c.Node != "Mac" {
		return false, nil
	}
	raw, err := readPrivate(physicalFile)
	if _, e := os.Lstat(physicalFile); os.IsNotExist(e) {
		return false, nil
	}
	var cfg physicalConfig
	if runtime.GOOS != "darwin" || err != nil || mesh.Decode(raw, &cfg) != nil || !cfg.valid(c) {
		return false, unavailable
	}
	if !serve {
		return true, nil
	}
	// Preserve TLS SNI, name/chain verification and the fixed authority. Only
	// this observer's two HTTPS calls are pinned. No system or browser settings.
	httpClient.Transport.(*http.Transport).DialContext = managerDial(cfg.Manager, dialPhysical)
	for role, addr := range sockets {
		target := strings.TrimPrefix(c.contacts()[role], "tcp://")
		go listenPhysical(role, addr, target)
	}
	return true, nil
}

type dialFunc func(context.Context, string) (net.Conn, error)

func managerDial(ip string, dial dialFunc) func(context.Context, string, string) (net.Conn, error) {
	return func(ctx context.Context, network, addr string) (net.Conn, error) {
		if network != "tcp" || "https://"+addr != origin+":443" {
			return nil, unavailable
		}
		return dial(ctx, net.JoinHostPort(ip, "443"))
	}
}

func listenPhysical(role, addr, target string) {
	// Rebinding after a sleep or a local conflict must not stop the other contact.
	for {
		ln, err := net.Listen("tcp4", addr)
		if err == nil {
			listening[role].Store(true)
			servePhysical(ln, target, dialPhysical)
			listening[role].Store(false)
			ln.Close()
		}
		time.Sleep(5 * time.Second)
	}
}

// Fail closed on either half of a failed tunnel. The mesh has its own keepalives
// and handshake. Never let an idle local client hold a slot indefinitely.
func servePhysical(ln net.Listener, target string, dial dialFunc) {
	slots := make(chan struct{}, 3)
	for {
		c, err := ln.Accept()
		if err != nil {
			return
		}
		select {
		case slots <- struct{}{}:
			go func() {
				defer func() { <-slots }()
				defer c.Close()
				ctx, cancel := context.WithTimeout(context.Background(), 6*time.Second)
				upstream, err := dial(ctx, target)
				cancel()
				if err != nil {
					return
				}
				defer upstream.Close()
				done := make(chan struct{}, 1)
				go func() { pump(upstream, c); done <- struct{}{} }()
				pump(c, upstream)
				c.Close()
				upstream.Close()
				<-done
			}()
		default:
			c.Close()
		}
	}
}

func pump(dst, src net.Conn) {
	defer dst.Close()
	defer src.Close()
	buf := make([]byte, 32*1024)
	for {
		if src.SetReadDeadline(time.Now().Add(90*time.Second)) != nil {
			return
		}
		n, err := src.Read(buf)
		if n > 0 {
			if dst.SetWriteDeadline(time.Now().Add(15*time.Second)) != nil {
				return
			}
			if sent, e := dst.Write(buf[:n]); e != nil || sent != n {
				return
			}
		}
		if err != nil {
			return
		}
	}
}
