package main

import (
	"context"
	"net"
	"net/netip"
	"os/exec"
	"strconv"
	"strings"
	"syscall"
	"time"
)

func scopedDefault(name string, output []byte) bool {
	fields := strings.Fields(string(output))
	for i, field := range fields {
		if field == "interface:" && i+1 < len(fields) {
			return fields[i+1] == name
		}
	}
	return false
}
func physicalInterfaces(ctx context.Context) []int {
	var result []int
	ifaces, err := net.Interfaces()
	if err != nil {
		return nil
	}
	for _, iface := range ifaces {
		if !strings.HasPrefix(iface.Name, "en") || iface.Flags&net.FlagUp == 0 || iface.Flags&net.FlagRunning == 0 ||
			iface.Flags&(net.FlagLoopback|net.FlagPointToPoint) != 0 {
			continue
		}
		if _, err := strconv.ParseUint(iface.Name[2:], 10, 16); err != nil {
			continue
		}
		addrs, err := iface.Addrs()
		if err != nil {
			continue
		}
		usable := false
		for _, addr := range addrs {
			prefix, e := netip.ParsePrefix(addr.String())
			if e == nil && prefix.Addr().Is4() && prefix.Addr().IsGlobalUnicast() {
				usable = true
				break
			}
		}
		if !usable {
			continue
		}
		lookup, cancel := context.WithTimeout(ctx, time.Second)
		cmd := exec.CommandContext(lookup, "/sbin/route", "-n", "get", "-ifscope", iface.Name, "default")
		cmd.Env = []string{"PATH=/usr/bin:/bin", "LANG=C"}
		data, e := cmd.Output()
		cancel()
		if e == nil && scopedDefault(iface.Name, data) {
			result = append(result, iface.Index)
		}
	}
	return result
}

// IP_BOUND_IF on one IPv4 socket only. A failed or missing physical route
// never falls through to an unbound connect on the system VPN/default route.
func dialPhysical(ctx context.Context, target string) (net.Conn, error) {
	ap, err := netip.ParseAddrPort(target)
	if err != nil || !ap.Addr().Is4() {
		return nil, unavailable
	}
	indices := physicalInterfaces(ctx)
	for i, index := range indices {
		d := net.Dialer{Timeout: 5 * time.Second, KeepAlive: 15 * time.Second, Control: func(_, _ string, raw syscall.RawConn) error {
			var setErr error
			if err := raw.Control(func(fd uintptr) {
				setErr = syscall.SetsockoptInt(int(fd), syscall.IPPROTO_IP, syscall.IP_BOUND_IF, index)
			}); err != nil {
				return err
			}
			return setErr
		}}
		if deadline, ok := ctx.Deadline(); ok {
			d.Timeout = time.Until(deadline) / time.Duration(len(indices)-i)
		}
		if conn, e := d.DialContext(ctx, "tcp4", target); e == nil {
			return conn, nil
		}
	}
	return nil, unavailable
}
