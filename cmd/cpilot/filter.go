package main

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"net"
	"net/netip"
	"os/exec"
	"strings"
	"time"
)

// Native mode is opt-in. Only the new overlay interface is in scope.
// The kernel lease lapses if this process is unable to refresh the rules.
type guard struct {
	table   string
	version uint64
	refresh time.Time
}

func (c config) iface() string { return "cp" + sha([]byte(c.Instance))[:10] }

func nft(input string, args ...string) ([]byte, error) {
	ctx, cancel := context.WithTimeout(context.Background(), 2*time.Second)
	defer cancel()
	cmd := exec.CommandContext(ctx, "/usr/sbin/nft", args...)
	cmd.Env = baseEnv
	cmd.Stdin = strings.NewReader(input)
	b, err := cmd.Output()
	if err != nil {
		return nil, errors.New("failed to apply or inspect the dedicated overlay filter")
	}
	return b, nil
}

func (g *guard) clear() error {
	if g.table == "" {
		return nil
	}
	_, err := nft("", "delete", "table", "inet", g.table)
	if err == nil {
		g.table = ""
	}
	return err
}

func filterBatch(c config, table string, allowed []source, now time.Time, first bool) (string, map[string]bool, error) {
	var batch strings.Builder
	t := "inet " + table
	if first {
		fmt.Fprintf(&batch, "create table %s\nadd set %s peers { type ipv4_addr; flags timeout; }\n", t, t)
		fmt.Fprintf(&batch, "add chain %s input { type filter hook input priority -25; policy accept; }\n", t)
		fmt.Fprintf(&batch, "add rule %s input iifname %q ip daddr %s ip saddr @peers tcp dport %d return\n", t, c.iface(), c.IP, c.Sync)
		// Outbound connections receive replies on ephemeral ports. Require a
		// current source lease even when conntrack still knows the flow.
		fmt.Fprintf(&batch, "add rule %s input iifname %q ip daddr %s ip saddr @peers meta l4proto tcp ct direction reply ct state established return\n", t, c.iface(), c.IP)
		fmt.Fprintf(&batch, "add rule %s input iifname %q counter drop\n", t, c.iface())
		fmt.Fprintf(&batch, "add chain %s forward { type filter hook forward priority -25; policy accept; }\n", t)
		fmt.Fprintf(&batch, "add rule %s forward iifname %q drop\nadd rule %s forward oifname %q drop\n", t, c.iface(), t, c.iface())
	} else {
		fmt.Fprintf(&batch, "flush set %s peers\n", t)
	}
	expected := map[string]bool{}
	for _, peer := range allowed {
		ip, err := netip.ParseAddr(peer.IPv4)
		if err != nil || !ip.Is4() || !ip.IsPrivate() || peer.IPv4 == c.IP || expected[peer.IPv4] {
			return "", nil, errors.New("invalid peer set")
		}
		// Round down. Never grant an extra second to a near-expiry entry.
		ttl := min(peer.Expires-now.Unix()-1, 15)
		if ttl <= 0 {
			continue
		}
		fmt.Fprintf(&batch, "add element %s peers { %s timeout %ds }\n", t, peer.IPv4, ttl)
		expected[peer.IPv4] = true
	}
	return batch.String(), expected, nil
}

func (g *guard) update(c config, s snapshot) error {
	if !c.Native {
		return nil
	}
	now := time.Now()
	if g.version == s.Status.Head.Version && now.Before(g.refresh) {
		return nil
	}
	first := g.table == ""
	table := "cp_node_" + sha([]byte(c.Instance))[:16]
	if first {
		if _, err := net.InterfaceByName(c.iface()); err == nil {
			return errors.New("overlay interface already exists")
		}
		// An interrupted previous run can leave our private table. Never
		// delete an unrecognised table, even on a matching truncated name.
		if b, err := nft("", "list", "table", "inet", table); err == nil {
			if !strings.Contains(string(b), fmt.Sprintf("iifname %q", c.iface())) {
				return errors.New("unexpected filter table already exists")
			}
			g.table = table
			if err = g.clear(); err != nil {
				return err
			}
		}
	}
	rules, expected, err := filterBatch(c, table, s.Ingress.Sources, now, first)
	if err != nil {
		return err
	}
	if _, err = nft(rules, "-f", "-"); err != nil {
		return err
	}
	g.table = table
	b, err := nft("", "-j", "list", "set", "inet", table, "peers")
	if err != nil {
		return err
	}
	var result struct {
		Nftables []struct {
			Set *struct {
				Elem []struct{ Elem struct{ Val string } }
			}
		}
	}
	if json.Unmarshal(b, &result) != nil {
		return errors.New("invalid filter readback")
	}
	found := false
	for _, row := range result.Nftables {
		if row.Set == nil {
			continue
		}
		found = true
		for _, peer := range row.Set.Elem {
			if !expected[peer.Elem.Val] {
				return errors.New("unexpected address in kernel set")
			}
			delete(expected, peer.Elem.Val)
		}
	}
	if !found || len(expected) != 0 {
		return errors.New("kernel address set missing signed entries")
	}
	g.version = s.Status.Head.Version
	g.refresh = now.Add(4 * time.Second)
	return nil
}
