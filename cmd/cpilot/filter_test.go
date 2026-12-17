package main

import (
	"errors"
	"net"
	"strings"
	"testing"
	"time"
)

func TestFilterShutdownParserConfirmsAnEmptySet(t *testing.T) {
	peers, err := parseFilterPeers([]byte(`{"nftables":[{"metainfo":{"version":1}},{"set":{"family":"inet","name":"peers","table":"cp_node_test","type":"ipv4_addr","elem":[]}}]}`), "cp_node_test")
	must(t, err)
	if len(peers) != 0 {
		t.Fatalf("empty readback contained peers: %#v", peers)
	}
	peers, err = parseFilterPeers([]byte(`{"nftables":[{"set":{"family":"inet","name":"peers","table":"cp_node_test","type":"ipv4_addr","elem":[{"elem":{"val":"10.1.2.3"}}]}}]}`), "cp_node_test")
	must(t, err)
	if !peers["10.1.2.3"] {
		t.Fatal("readback omitted an allowed peer")
	}
	if _, err = parseFilterPeers([]byte(`{"nftables":[]}`), "cp_node_test"); err == nil {
		t.Fatal("missing kernel set was accepted")
	}
	if filterFlushBatch("cp_node_test") != "flush set inet cp_node_test peers\n" {
		t.Fatal("shutdown did not flush peer leases")
	}
	cfg := config{Instance: "shutdown-test"}
	g := guard{table: "cp_node_test"}
	cleared := false
	ops := filterStopOps{
		flush: func(table string) error { return nil },
		peers: func(table string) (map[string]bool, error) { return map[string]bool{}, nil },
		interfaces: func() ([]net.Interface, error) {
			return []net.Interface{{Name: cfg.iface()}}, nil
		},
		clear: func() error { cleared = true; g.table = ""; return nil },
	}
	if err := g.stopWith(cfg, ops); err == nil || cleared || g.table == "" {
		t.Fatal("filter was removed while its overlay interface remained")
	}
	ops.interfaces = func() ([]net.Interface, error) { return nil, nil }
	if err := g.stopWith(cfg, ops); err != nil || !cleared || g.table != "" {
		t.Fatal("detached overlay filter was not removed")
	}
}

func TestFilterShutdownKeepsTableUntilEveryCheckPasses(t *testing.T) {
	cfg := config{Instance: "shutdown-fail-closed"}
	for _, tc := range []struct {
		name string
		ops  filterStopOps
	}{
		{
			name: "flush failed",
			ops: filterStopOps{
				flush: func(string) error { return errors.New("flush") },
			},
		},
		{
			name: "set readback failed",
			ops: filterStopOps{
				flush: func(string) error { return nil },
				peers: func(string) (map[string]bool, error) { return nil, errors.New("readback") },
			},
		},
		{
			name: "set is not empty",
			ops: filterStopOps{
				flush: func(string) error { return nil },
				peers: func(string) (map[string]bool, error) { return map[string]bool{"10.1.2.3": true}, nil },
			},
		},
		{
			name: "interface inspection failed",
			ops: filterStopOps{
				flush:      func(string) error { return nil },
				peers:      func(string) (map[string]bool, error) { return map[string]bool{}, nil },
				interfaces: func() ([]net.Interface, error) { return nil, errors.New("interfaces") },
			},
		},
	} {
		t.Run(tc.name, func(t *testing.T) {
			g := guard{table: "cp_node_test"}
			cleared := false
			ops := tc.ops
			ops.clear = func() error { cleared = true; return nil }
			if err := g.stopWith(cfg, ops); err == nil || cleared || g.table == "" {
				t.Fatalf("unconfirmed shutdown removed the guard: err=%v cleared=%v table=%q", err, cleared, g.table)
			}
		})
	}
}

func TestFilterCannotReopenAfterUnconfirmedShutdown(t *testing.T) {
	refresh := time.Now().Add(time.Minute)
	g := guard{table: "cp_node_test", version: 7, refresh: refresh, stopping: true}
	cfg := config{Native: true, Instance: "shutdown-retry"}
	if err := g.update(cfg, snapshot{}); err == nil {
		t.Fatal("filter update reopened a path after shutdown was unconfirmed")
	}
	if g.table != "cp_node_test" || g.version != 7 || !g.refresh.Equal(refresh) || !g.stopping {
		t.Fatalf("unconfirmed shutdown state was lost: %#v", g)
	}
}

func TestFilterFreshnessRequiresAnInstalledTable(t *testing.T) {
	now := time.Now()
	g := guard{version: 7, refresh: now.Add(time.Minute)}
	if g.fresh(7, now) {
		t.Fatal("cached version skipped creation of a missing filter table")
	}
	g.table = "cp_node_test"
	if !g.fresh(7, now) {
		t.Fatal("live table did not honor its short refresh interval")
	}
	g.version = 0
	g.refresh = time.Time{}
	if g.fresh(7, now) {
		t.Fatal("stopped table was treated as a current kernel filter")
	}
}

func TestStopConfirmsSupervisorHealthState(t *testing.T) {
	a := app{root: t.TempDir()}
	if err := a.confirmStopped(); err != nil {
		t.Fatalf("missing health record should keep first stop idempotent: %v", err)
	}
	for _, state := range []string{"ready", "failed", "starting"} {
		must(t, save(a.path("service.json"), health{State: state}))
		if err := a.confirmStopped(); err == nil {
			t.Fatalf("state %q falsely confirmed shutdown", state)
		}
	}
	must(t, save(a.path("service.json"), health{State: "failed"}))
	filterChecked := false
	filterErr := errors.New("native filter not yet confirmed")
	err := a.confirmStoppedWith(func() error {
		filterChecked = true
		return filterErr
	})
	if !filterChecked || !errors.Is(err, filterErr) {
		t.Fatal("unclean supervisor exit skipped residual filter cleanup")
	}
	must(t, save(a.path("service.json"), health{State: "stopped"}))
	if err := a.confirmStopped(); err != nil {
		t.Fatalf("stopped state was not accepted: %v", err)
	}
}

func TestStopWillNotCleanUpAnotherRunningSupervisor(t *testing.T) {
	a := app{root: t.TempDir()}
	f, err := lock(a.path("service.lock"))
	must(t, err)
	defer f.Close()
	if !errors.Is(a.confirmStopped(), errBusy) {
		t.Fatal("cleanup raced with a new service")
	}
}

func TestMissingTableDoesNotProveInterfaceRemoval(t *testing.T) {
	cfg := config{Instance: "orphan"}
	g := guard{}
	ops := filterStopOps{interfaces: func() ([]net.Interface, error) {
		return []net.Interface{{Name: cfg.iface()}}, nil
	}}
	if g.stopWith(cfg, ops) == nil {
		t.Fatal("orphan interface reported clean")
	}
	ops.interfaces = func() ([]net.Interface, error) { return nil, errors.New("unavailable") }
	if g.stopWith(cfg, ops) == nil {
		t.Fatal("failed inspection reported clean")
	}
	ops.interfaces = func() ([]net.Interface, error) { return nil, nil }
	must(t, g.stopWith(cfg, ops))
}

func TestRecoveredFilterOwnership(t *testing.T) {
	// Keep the same object and expression layout as nft -j list table.
	const match = `{"match":{"op":"==","left":{"meta":{"key":"iifname"}},"right":"cp0123456789"}}`
	const source = `{"match":{"op":"==","left":{"payload":{"protocol":"ip","field":"saddr"}},"right":"@peers"}}`
	const permit = `{"rule":{"family":"inet","table":"cp_node_test","chain":"input","expr":[` + match + `,{},` + source + `,{"return":null}]}}`
	const block = `{"rule":{"family":"inet","table":"cp_node_test","chain":"forward","expr":[` + match + `,{"drop":null}]}}`
	raw := `{"nftables":[
		{"metainfo":{"version":"1.1.3"}},
		{"table":{"family":"inet","name":"cp_node_test"}},
		{"chain":{"family":"inet","table":"cp_node_test","name":"input","type":"filter","hook":"input","prio":-25}},
		{"chain":{"family":"inet","table":"cp_node_test","name":"forward","type":"filter","hook":"forward","prio":-25}},
		{"set":{"family":"inet","table":"cp_node_test","name":"peers","type":"ipv4_addr"}},
		` + permit + `,` + permit + `,
		{"rule":{"family":"inet","table":"cp_node_test","chain":"input","expr":[` + match + `,{"counter":{}},{"drop":null}]}},
		` + block + `,` + strings.Replace(block, "iifname", "oifname", 1) + `]}`
	check := func(raw string) error { return validateFilterOwner([]byte(raw), "cp_node_test", "cp0123456789") }
	must(t, check(raw))
	for _, tc := range [][2]string{
		{"cp0123456789", "cp01234567890"}, {"cp_node_test", "cp_node_other"},
		{"@peers", "@other"}, {"iifname", "oifname"}, {"-25", "-26"},
		{permit + ",", ""}, {block, block + "," + block}, {"drop", "accept"},
		{`"right":"cp0123456789"`, `"comment":"cp0123456789"`},
	} {
		if check(strings.Replace(raw, tc[0], tc[1], 1)) == nil {
			t.Errorf("accepted unrelated table after replacing %q with %q", tc[0], tc[1])
		}
	}
}

func TestFilterTableDiscoveryUsesExactInetTable(t *testing.T) {
	for _, tc := range []struct {
		name string
		raw  string
		want bool
		bad  bool
	}{
		{name: "matching table", raw: `{"nftables":[{"metainfo":{"version":"1.0"}},{"table":{"family":"inet","name":"cp_node_abc"}}]}`, want: true},
		{name: "other family", raw: `{"nftables":[{"table":{"family":"ip","name":"cp_node_abc"}}]}`},
		{name: "other name", raw: `{"nftables":[{"table":{"family":"inet","name":"cp_node_abcd"}}]}`},
		{name: "no table", raw: `{"nftables":[{"metainfo":{"version":"1.0"}}]}`},
		{name: "malformed document", raw: `{"nftables":`, bad: true},
		{name: "malformed table", raw: `{"nftables":[{"table":{"family":"inet"}}]}`, bad: true},
	} {
		t.Run(tc.name, func(t *testing.T) {
			got, err := filterTablePresent([]byte(tc.raw), "cp_node_abc")
			if (err != nil) != tc.bad || got != tc.want {
				t.Fatalf("filter table discovery = %v, %v, want %v, malformed=%v", got, err, tc.want, tc.bad)
			}
		})
	}
}
