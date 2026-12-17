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
	table    string
	version  uint64
	refresh  time.Time
	stopping bool
}

type filterStopOps struct {
	flush      func(string) error
	peers      func(string) (map[string]bool, error)
	interfaces func() ([]net.Interface, error)
	clear      func() error
}

func (c config) iface() string { return "cp" + sha([]byte(c.Instance))[:10] }

func (g guard) fresh(version uint64, now time.Time) bool {
	return g.table != "" && g.version == version && now.Before(g.refresh)
}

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

// Stop revokes every overlay source before removing the guard. If the TUN
// device still exists, retain the empty allow set and its drop rules. This
// closes established traffic immediately and fails closed during teardown.
func (g *guard) stop(c config) (err error) {
	if !c.Native && g.table == "" {
		return nil
	}
	defer func() {
		g.version = 0
		g.refresh = time.Time{}
		g.stopping = err != nil
	}()
	// Always recheck ownership. A prior attempt may have failed while
	// another supervisor or an operator was cleaning up the old table.
	if err = g.discover(c); err != nil {
		return err
	}
	return g.stopWith(c, filterStopOps{
		flush: func(table string) error {
			_, err := nft(filterFlushBatch(table), "-f", "-")
			return err
		},
		peers:      filterPeers,
		interfaces: net.Interfaces,
		clear:      g.clear,
	})
}

// A crashed supervisor can leave its kernel table behind after the Go guard
// state has disappeared. Adopt only the deterministic table for this local
// instance, and only when its input rule names the matching overlay interface.
func (g *guard) discover(c config) error {
	table := "cp_node_" + sha([]byte(c.Instance))[:16]
	b, err := nft("", "-j", "list", "tables")
	if err != nil {
		return err
	}
	present, err := filterTablePresent(b, table)
	if err != nil {
		return err
	}
	if !present {
		g.table = ""
		return nil
	}
	body, err := nft("", "-j", "list", "table", "inet", table)
	if err != nil {
		return err
	}
	if err = validateFilterOwner(body, table, c.iface()); err != nil {
		return err
	}
	g.table = table
	return nil
}

func (g *guard) stopWith(c config, ops filterStopOps) error {
	if g.table != "" {
		if err := ops.flush(g.table); err != nil {
			return err
		}
		peers, err := ops.peers(g.table)
		if err != nil || len(peers) != 0 {
			return errors.New("could not confirm an empty overlay allow set")
		}
	}
	interfaces, err := ops.interfaces()
	if err != nil {
		return errors.New("could not confirm overlay interface teardown")
	}
	for _, iface := range interfaces {
		if iface.Name == c.iface() {
			return errors.New("overlay interface remains; cannot confirm teardown")
		}
	}
	if g.table == "" {
		return nil
	}
	return ops.clear()
}

func filterFlushBatch(table string) string {
	return fmt.Sprintf("flush set inet %s peers\n", table)
}

func filterTablePresent(raw []byte, wanted string) (bool, error) {
	var result struct {
		Nftables *[]json.RawMessage `json:"nftables"`
	}
	if json.Unmarshal(raw, &result) != nil || result.Nftables == nil {
		return false, errors.New("invalid nftables table list")
	}
	for _, row := range *result.Nftables {
		var item struct {
			Table *struct {
				Family string `json:"family"`
				Name   string `json:"name"`
			} `json:"table"`
		}
		if json.Unmarshal(row, &item) != nil {
			return false, errors.New("invalid nftables table entry")
		}
		if item.Table == nil {
			continue
		}
		if item.Table.Family == "" || item.Table.Name == "" {
			return false, errors.New("invalid nftables table entry")
		}
		if item.Table.Family == "inet" && item.Table.Name == wanted {
			return true, nil
		}
	}
	return false, nil
}

func filterPeers(table string) (map[string]bool, error) {
	b, err := nft("", "-j", "list", "set", "inet", table, "peers")
	if err != nil {
		return nil, err
	}
	return parseFilterPeers(b, table)
}

// A name match or a comment mentioning our interface is not proof of
// ownership. Check the actual hooks and interface-scoped rules. Never delete
// a table with additional chains, sets, rules, or an unknown object.
func validateFilterOwner(b []byte, table, iface string) error {
	foreign := errors.New("unexpected filter table already exists")
	var doc struct{ Nftables []map[string]json.RawMessage }
	if table == "" || iface == "" || json.Unmarshal(b, &doc) != nil {
		return foreign
	}
	want := map[string]int{"table": 1, "set": 1, "input": 1, "forward": 1,
		"input/iifname/return": 2, "input/iifname/drop": 1,
		"forward/iifname/drop": 1, "forward/oifname/drop": 1}
	for _, row := range doc.Nftables {
		if len(row) != 1 {
			return foreign
		}
		for kind, raw := range row {
			if kind == "metainfo" {
				continue
			}
			var v struct {
				Family, Table, Name, Type, Hook, Chain string
				Prio                                   int
				Expr                                   []map[string]json.RawMessage
			}
			if json.Unmarshal(raw, &v) != nil || v.Family != "inet" ||
				(kind != "table" && v.Table != table) {
				return foreign
			}
			key := kind
			switch kind {
			case "table":
				if v.Name != table {
					return foreign
				}
			case "set":
				if v.Name != "peers" || v.Type != "ipv4_addr" {
					return foreign
				}
			case "chain":
				if v.Type != "filter" || v.Name != v.Hook || v.Prio != -25 ||
					(v.Name != "input" && v.Name != "forward") {
					return foreign
				}
				key = v.Name
			case "rule":
				if len(v.Expr) < 2 {
					return foreign
				}
				var match struct {
					Op, Right string
					Left      struct{ Meta struct{ Key string } }
				}
				if json.Unmarshal(v.Expr[0]["match"], &match) != nil ||
					match.Op != "==" || match.Right != iface {
					return foreign
				}
				last := v.Expr[len(v.Expr)-1]
				verdict := "drop"
				if _, ok := last["return"]; ok {
					verdict = "return"
					// Both return rules depend on the leased source set.
					if len(v.Expr) < 4 || !matchesPeerSet(v.Expr[2]["match"]) {
						return foreign
					}
				} else if _, ok := last["drop"]; !ok || (len(v.Expr) != 2 &&
					(len(v.Expr) != 3 || v.Expr[1]["counter"] == nil)) {
					return foreign
				}
				key = v.Chain + "/" + match.Left.Meta.Key + "/" + verdict
			default:
				return foreign
			}
			if want[key] <= 0 {
				return foreign
			}
			want[key]--
		}
	}
	for _, n := range want {
		if n != 0 {
			return foreign
		}
	}
	return nil
}

func matchesPeerSet(raw json.RawMessage) bool {
	var match struct {
		Op, Right string
		Left      struct {
			Payload struct{ Protocol, Field string }
		}
	}
	return json.Unmarshal(raw, &match) == nil && match.Op == "==" && match.Right == "@peers" &&
		match.Left.Payload.Protocol == "ip" && match.Left.Payload.Field == "saddr"
}

func parseFilterPeers(b []byte, table string) (map[string]bool, error) {
	var result struct {
		Nftables []struct {
			Set *struct {
				Family, Table, Name, Type string
				Elem                      []struct{ Elem struct{ Val string } }
			}
		}
	}
	if json.Unmarshal(b, &result) != nil {
		return nil, errors.New("invalid filter readback")
	}
	found := false
	peers := map[string]bool{}
	for _, row := range result.Nftables {
		if row.Set == nil {
			continue
		}
		if found || row.Set.Family != "inet" || row.Set.Table != table ||
			row.Set.Name != "peers" || row.Set.Type != "ipv4_addr" {
			return nil, errors.New("unexpected overlay allow set")
		}
		found = true
		for _, peer := range row.Set.Elem {
			ip, err := netip.ParseAddr(peer.Elem.Val)
			if err != nil || !ip.Is4() || peers[peer.Elem.Val] {
				return nil, errors.New("invalid address in overlay allow set")
			}
			peers[peer.Elem.Val] = true
		}
	}
	if !found {
		return nil, errors.New("overlay allow set is missing")
	}
	return peers, nil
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
	if g.stopping {
		return errors.New("previous overlay filter shutdown is not confirmed")
	}
	now := time.Now()
	if g.fresh(s.Status.Head.Version, now) {
		return nil
	}
	first := g.table == ""
	table := "cp_node_" + sha([]byte(c.Instance))[:16]
	if first {
		// Startup must meet exactly the same cleanup conditions as stop,
		// including when no table exists but a stale interface remains.
		if err := g.stop(c); err != nil {
			return err
		}
		now = time.Now()
	}
	rules, expected, err := filterBatch(c, table, s.Ingress.Sources, now, first)
	if err != nil {
		return err
	}
	if _, err = nft(rules, "-f", "-"); err != nil {
		return err
	}
	g.table = table
	actual, err := filterPeers(table)
	if err != nil {
		return err
	}
	for peer := range actual {
		if !expected[peer] {
			return errors.New("unexpected address in kernel set")
		}
		delete(expected, peer)
	}
	if len(expected) != 0 {
		return errors.New("kernel address set missing signed entries")
	}
	g.version = s.Status.Head.Version
	g.refresh = now.Add(4 * time.Second)
	return nil
}
