package main

import (
	"clusterpilot/web/mesh"
	"context"
	"encoding/json"
	"fmt"
	"io"
	"net/netip"
	"os/exec"
	"strings"
	"time"
)

// URLs are local inventory, provisioned once by the operator, never sent to A.
type local struct {
	Node     string `json:"role"`
	HongKong string `json:"primary"`
	Turkey   string `json:"relay"`
}

func (c local) valid() bool {
	if !mesh.Member(c.Node) || c.HongKong == c.Turkey {
		return false
	}
	for _, addr := range []string{c.HongKong, c.Turkey} {
		ip, err := netip.ParseAddr(addr)
		if err != nil || !ip.Is4() || !ip.IsGlobalUnicast() || ip.IsPrivate() {
			return false
		}
	}
	return true
}
func (c local) contacts() map[string]string {
	m := map[string]string{"D": "tcp://" + c.Turkey + ":21776"}
	if c.Node != "B" {
		m["B"] = "tcp://" + c.HongKong + ":11010"
	}
	return m
}

var addresses = map[string]string{"A": "10.247.63.1", "B": "10.247.63.2", "C": "10.247.63.3", "Mac": "10.247.63.10"}
var portals = map[string]string{"A": "15888", "B": "15888", "C": "17458", "Mac": "17459"}

// Addresses and foreign relay labels stay local. Never derive a connector
// address from the spelling of a node ID or from a remote observation.
type inventory struct {
	topology   mesh.Topology
	ips        map[string]string
	relayNames map[string]string
}

func (inv inventory) valid() bool {
	t := inv.topology
	if len(inv.ips) != len(t.Members()) {
		return false
	}
	seen := map[string]bool{}
	for id, value := range inv.ips {
		addr, err := netip.ParseAddr(value)
		if !t.Member(id) || err != nil || !addr.Is4() || !addr.IsPrivate() || seen[value] {
			return false
		}
		seen[value] = true
	}
	expected := 0
	for _, id := range t.Contacts() {
		if t.RelayOnly(id) {
			name := inv.relayNames[id]
			if name == "" || seen[name] {
				return false
			}
			seen[name] = true
			expected++
		}
	}
	return len(inv.relayNames) == expected
}

type rpc func(any, ...string) bool

func newCLI(bin, port string) rpc {
	return func(dst any, args ...string) bool {
		ctx, cancel := context.WithTimeout(context.Background(), 3*time.Second)
		defer cancel()
		cmd := exec.CommandContext(ctx, bin, append([]string{"-p", "127.0.0.1:" + port, "-o", "json"}, args...)...)
		cmd.Env = []string{"PATH=/usr/bin:/bin", "LANG=C"}
		pipe, err := cmd.StdoutPipe()
		if err != nil || cmd.Start() != nil {
			return false
		}
		out, err := io.ReadAll(io.LimitReader(pipe, 128*1024+1))
		pipe.Close()
		return cmd.Wait() == nil && err == nil && len(out) <= 128*1024 && (dst == nil || json.Unmarshal(out, dst) == nil)
	}
}

type connector struct {
	URL struct {
		URL string `json:"url"`
	} `json:"url"`
	Status *int `json:"status"`
}
type peer struct {
	ID   string `json:"id"`
	IP   string `json:"ipv4"`
	Name string `json:"hostname"`
	Cost string `json:"cost"`
}
type hop struct {
	IP       string `json:"ipv4"`
	Name     string `json:"hostname"`
	Hops     int    `json:"path_len"`
	Next     string `json:"next_hop_ipv4"`
	NextName string `json:"next_hop_hostname"`
}

func links(cli rpc, contacts map[string]string) (map[string]string, bool) {
	var rows []connector
	if !cli(&rows, "connector", "list") || rows == nil {
		return nil, false
	}
	result := map[string]string{}
	for k := range contacts {
		result[k] = "missing"
	}
	for _, row := range rows {
		id := ""
		for k, url := range contacts {
			if row.URL.URL == url {
				id = k
			}
		}
		if id == "" {
			return nil, false
		}
		if result[id] != "missing" || row.Status == nil {
			result[id] = "unknown"
			continue
		}
		result[id] = "down"
		if *row.Status == 0 {
			result[id] = "up"
		}
	}
	return result, true
}

func sameOverlayAddress(candidate, expected string) bool {
	if addr, err := netip.ParseAddr(candidate); err == nil {
		return addr.Is4() && addr.String() == expected
	}
	prefix, err := netip.ParsePrefix(candidate)
	return err == nil && prefix.Addr().Is4() && prefix.Addr().String() == expected
}

func (inv inventory) peers(cli rpc, role string) (map[string]peer, bool) {
	var rows []peer
	if !cli(&rows, "peer") {
		return nil, false
	}
	result := map[string]peer{}
	for _, p := range rows {
		id := ""
		// Different members can see multiple foreign-relay advertisements
		// with this display name. Only a directly adjacent relay is a
		// candidate for a local connector. Duplicate direct peers conflict.
		if p.IP == "" && p.Cost == "p2p" {
			for k, name := range inv.relayNames {
				if p.Name == name {
					id = k
				}
			}
		}
		for k, ip := range inv.ips {
			if sameOverlayAddress(p.IP, ip) {
				id = k
			}
		}
		if p.Cost == "Local" && id != role {
			return nil, false
		}
		if id != "" {
			if _, found := result[id]; found {
				// Retain an ambiguous entry so that its absence cannot be
				// inferred. A conflict on our own ID still fails the whole read.
				result[id] = peer{}
				continue
			}
			result[id] = p
		}
	}
	return result, result[role].Cost == "Local"
}

// Require a consistent peer AND route observation. A connector, peer label
// or next hop by itself is not enough evidence of a direct or relayed path.
func (inv inventory) routes(cli rpc, r *mesh.Report, known map[string]peer) {
	var rows []hop
	if !cli(&rows, "route") || len(rows) == 0 {
		return
	}
	table := map[string]hop{}
	for _, h := range rows {
		ip, _, _ := strings.Cut(h.IP, "/")
		if ip == "" {
			continue
		}
		if _, ok := table[ip]; ok {
			// A stale route during replacement invalidates this destination
			// only. Do not discard observations of independent paths.
			table[ip] = hop{}
			continue
		}
		table[ip] = h
	}
	for id := range r.Paths {
		p, seen := known[id]
		h, found := table[inv.ips[id]]
		if !seen && !found {
			r.Paths[id] = "absent"
			continue
		}
		if !seen || !found || p.Name == "" || p.Name != h.Name {
			continue
		}
		if p.Cost == "p2p" && h.Hops == 1 && h.Next == "DIRECT" {
			r.Paths[id] = "direct"
			continue
		}
		if p.Cost != "relay(2)" || h.Hops != 2 {
			continue
		}
		for _, k := range inv.topology.Contacts() {
			if k == id || k == r.Node || known[k].Cost != "p2p" || known[k].Name == "" || r.Links[k] != "up" || h.NextName != known[k].Name {
				continue
			}
			nextIP, _, _ := strings.Cut(h.Next, "/")
			if (inv.topology.Member(k) && nextIP == inv.ips[k]) ||
				(inv.topology.RelayOnly(k) && (nextIP == "" || nextIP == "-")) {
				r.Paths[id] = k
			}
		}
	}
}

func observe(role string, policy mesh.Policy, contacts, ips map[string]string, cli rpc, repair bool) mesh.Report {
	return observeWithPhysical(role, policy, contacts, ips, cli, repair, false)
}

func observeWithPhysical(role string, policy mesh.Policy, contacts, ips map[string]string, cli rpc, repair, physical bool) mesh.Report {
	inv := inventory{mesh.Pilot(), ips, map[string]string{"D": "PublicServer_CP-D"}}
	r, _ := inv.observe(role, policy, contacts, cli, repair, physical)
	return r
}

func (inv inventory) observe(role string, policy mesh.Policy, contacts map[string]string, cli rpc, repair, physical bool) (mesh.Report, map[string]peer) {
	t := inv.topology
	r := mesh.Report{Node: role, Policy: policy, Links: map[string]string{}, Paths: map[string]string{}}
	expected := 0
	for _, id := range t.Contacts() {
		if role == id {
			r.Links[id] = "self"
		} else {
			r.Links[id] = "unknown"
			expected++
		}
	}
	for _, id := range t.Members() {
		if id != role {
			r.Paths[id] = "unknown"
		}
	}
	if !t.Allows(policy) || !t.Member(role) || !inv.valid() || len(contacts) != expected ||
		(!t.IsPilot() && (repair || physical)) {
		return r, nil
	}
	if expected == 2 && contacts[policy.Primary] == contacts[policy.Standby] {
		return r, nil
	}
	for _, k := range []string{policy.Primary, policy.Standby} {
		if k != role && contacts[k] == "" {
			return r, nil
		}
	}
	initial, ok := inv.peers(cli, role)
	if !ok {
		return r, nil
	}
	targets := map[string]string{}
	for k, v := range contacts {
		targets[k] = v
	}
	if physical {
		if role != "Mac" {
			return r, nil
		}
		for k, v := range sockets {
			targets["physical-"+k] = "tcp://" + v
		}
	}
	states, ok := links(cli, targets)
	if !ok {
		return r, nil
	}

	// Both contacts stay warm. Repair in approved order; do not wait for a
	// failed primary to come up, stop a session or alter the network file.
	if repair {
		for _, k := range []string{policy.Primary, policy.Standby} {
			if p, exists := initial[k]; exists && p == (peer{}) {
				continue
			}
			for _, which := range []string{"physical-" + k, k} {
				if states[which] == "missing" && (which == k || listening[k].Load()) {
					cli(nil, "connector", "add", targets[which])
					states, ok = links(cli, targets)
					if !ok {
						return r, nil
					}
				}
			}
		}
	}
	live, ok := inv.peers(cli, role)
	if !ok {
		return r, nil
	}
	// A read-only roster sample cannot span two different peer identities.
	// Preserve evidence for unaffected destinations.
	if !t.IsPilot() {
		points := t.Contacts()
		for _, id := range append(t.Members(), points[:]...) {
			before, had := initial[id]
			after, has := live[id]
			if had != has || before != after {
				live[id] = peer{}
			}
		}
	}
	for id := range contacts {
		v := states[id]
		if physical {
			alt := states["physical-"+id]
			if repair && !listening[id].Load() {
				alt = "missing"
			}
			if v == "unknown" || alt == "unknown" {
				v = "unknown"
			} else if alt == "up" || v == "missing" {
				v = alt
			}
		}
		if v == "up" && live[id].Cost != "p2p" {
			v = "unknown"
		}
		r.Links[id] = v
	}
	inv.routes(cli, &r, live)
	return r, live
}

func printReport(r mesh.Report) {
	fmt.Printf("node=%s revision=%d", r.Node, r.Policy.Revision)
	for _, id := range mesh.Pilot().Contacts() {
		fmt.Printf(" %s=%s", id, r.Links[id])
	}
	for _, k := range mesh.Pilot().Members() {
		if k != r.Node {
			fmt.Printf(" %s:%s", k, r.Paths[k])
		}
	}
	fmt.Println()
}
