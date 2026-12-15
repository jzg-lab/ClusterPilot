package main

import (
	"context"
	"io"
	"net"
	"slices"
	"testing"
	"time"

	"clusterpilot/web/mesh"
)

func TestMacDialerIsPinned(t *testing.T) {
	c := local{Node: "Mac", HongKong: "20.10.12.2", Turkey: "20.10.12.4"}
	p := physicalConfig{"20.10.12.1"}
	if !p.valid(c) {
		t.Fatal("valid inventory")
	}
	for _, invalid := range []string{"127.0.0.1", "10.0.0.2", "::1", "100.64.1.1", "198.18.0.1", c.Turkey, "", c.HongKong, "manager.example"} {
		if (physicalConfig{invalid}).valid(c) {
			t.Fatal("accepted invalid manager")
		}
	}
	c.Node = "C"
	if p.valid(c) {
		t.Fatal("unexpected physical mode")
	}
	calls := 0
	d := managerDial(p.Manager, func(_ context.Context, target string) (net.Conn, error) {
		if target != p.Manager+":443" {
			t.Fatal("wrong TLS endpoint")
		}
		calls++
		return nil, unavailable
	})
	for _, h := range []string{"localhost:443", "example.org:443", "cluster.aglearn.ai:80", "cluster.aglearn.ai:443"} {
		_, _ = d(t.Context(), "tcp", h)
	}
	if calls != 1 {
		t.Fatal("not constrained to enrolled server")
	}
}

func TestPhysicalPipeFixedUpstream(t *testing.T) {
	ln, err := net.Listen("tcp4", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	defer ln.Close()
	a, b := net.Pipe()
	defer b.Close()
	set := time.Now().Add(4 * time.Second)
	b.SetDeadline(set)
	go servePhysical(ln, "fixed-contact", func(ctx context.Context, target string) (net.Conn, error) {
		if _, ok := ctx.Deadline(); !ok || target != "fixed-contact" {
			t.Error("wrong target/timeout")
		}
		return a, nil
	})
	conn, err := net.Dial("tcp4", ln.Addr().String())
	if err != nil {
		t.Fatal(err)
	}
	defer conn.Close()
	conn.SetDeadline(set)
	forward := func(dst, src net.Conn, msg string) {
		go func() { _, _ = src.Write([]byte(msg)) }()
		buf := make([]byte, len(msg))
		if _, err := io.ReadFull(dst, buf); err != nil || string(buf) != msg {
			t.Fatal("pipe", err)
		}
	}
	forward(b, conn, "CONNECT arbitrary.test:443\n")
	forward(conn, b, "\x00\x01\xff")
	b.Close()
	if n, err := conn.Read(make([]byte, 1)); n != 0 || err != io.EOF {
		t.Fatal("upstream close did not release mesh")
	}
}

func TestPhysicalContactInventory(t *testing.T) {
	c := local{Node: "Mac", HongKong: "20.10.12.2", Turkey: "20.10.12.4"}
	var rows []connector
	var added []string
	put := func(url string, status int) {
		var x connector
		x.URL.URL = url
		x.Status = &status
		rows = append(rows, x)
	}
	put(c.contacts()["B"], 1)
	put(c.contacts()["D"], 1)
	peers := []peer{{"", addresses["Mac"], "me", "Local"}, {"", addresses["B"], "b", "p2p"}, {"", "", "PublicServer_CP-D", "p2p"}}
	rpc := func(dst any, args ...string) bool {
		switch args[0] {
		case "connector":
			switch args[1] {
			case "list":
				*dst.(*[]connector) = rows
			case "add":
				added = append(added, args[2])
				put(args[2], 0)
			default:
				t.Fatal("unexpected mutation")
			}
		case "peer":
			*dst.(*[]peer) = peers
		case "route":
			return false
		default:
			t.Fatal("unexpected CLI")
		}
		return true
	}
	run := func(ext bool) mesh.Report {
		return observeWithPhysical("Mac", mesh.Policy{Primary: "D", Standby: "B", Revision: 4}, c.contacts(), addresses, rpc, true, ext)
	}
	if run(true).Links["B"] != "down" || len(added) != 0 {
		t.Fatal("contact before listener")
	}
	for _, ready := range listening {
		ready.Store(true)
		defer ready.Store(false)
	}
	r := run(true)
	if r.Links["B"] != "up" || r.Links["D"] != "up" || !slices.Equal(added, []string{"tcp://" + sockets["D"], "tcp://" + sockets["B"]}) {
		t.Fatal("dual contact and order", r, added)
	}
	if run(false).Links["B"] != "unknown" {
		t.Fatal("unexpected local URL accepted")
	}
	peers = peers[:2]
	if run(true).Links["D"] != "unknown" {
		t.Fatal("no direct neighbor")
	}
	put("tcp://127.0.0.1:27463", 0)
	if run(true).Links["B"] != "unknown" || len(added) != 2 {
		t.Fatal("foreign contact")
	}
	rows = rows[:4]
	put("tcp://"+sockets["B"], 0)
	if run(true).Links["B"] != "unknown" {
		t.Fatal("duplicate contact")
	}
}
