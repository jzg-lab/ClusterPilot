package main

import (
	"encoding/json"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

func must(t *testing.T, err error) {
	t.Helper()
	if err != nil {
		t.Fatal(err)
	}
}

func fixture(t *testing.T, dir, key, version, arch string) string {
	t.Helper()
	d := filepath.Join(dir, "bundle-"+version)
	must(t, os.Mkdir(d, 0700))
	for _, name := range payload {
		var data string
		switch name {
		case "cpilot":
			data = "#!/bin/sh\necho 'ClusterPilot Node API 1'\n"
		case "clusterpilot-network":
			data = "#!/bin/sh\necho '{\"schema\":1}'\n"
		case "easytier-cli", "easytier-core":
			data = "#!/bin/sh\necho 'test 2.6.4-8428a89d'\n"
		default:
			data = "offline instructions " + version
		}
		must(t, os.WriteFile(filepath.Join(d, name), []byte(data), 0700))
	}
	_, err := signRelease(d, key, version, arch)
	must(t, err)
	return d
}

func installed(t *testing.T) (app, string, string, string) {
	t.Helper()
	root := t.TempDir()
	key := filepath.Join(root, "key")
	r, err := generateSigningKey(key)
	must(t, err)
	pin := r["pin"].(string)
	first := fixture(t, root, key, "101", platform())
	target := filepath.Join(root, "installed here")
	_, err = install(first, target, pin)
	must(t, err)
	a := app{root: target}
	info, err := a.metadata()
	must(t, err)
	return a.at(info.Active), key, first, pin
}

func TestReleaseChainAndRecovery(t *testing.T) {
	a, key, first, pin := installed(t)
	base := filepath.Dir(key)
	before, err := a.metadata()
	must(t, err)
	must(t, os.Mkdir(a.path("device"), 0700))
	sentinel := a.path("device", "decision")
	must(t, write(sentinel, []byte("never restore an old authority"), 0600))
	next := fixture(t, base, key, "102", platform())
	if _, err = a.maintenance("upgrade", fixture(t, base, key, "100", platform())); err == nil {
		t.Fatal("downgraded")
	}
	if _, err = a.maintenance("upgrade", fixture(t, base, key, "103", "other-arch")); err == nil {
		t.Fatal("accepted foreign platform")
	}
	if _, err = a.maintenance("repair", next); err == nil {
		t.Fatal("repair changed version")
	}
	if _, err = install(first, a.root, strings.Repeat("a", 64)); err == nil {
		t.Fatal("changed issuer")
	}
	_, err = a.maintenance("upgrade", next)
	must(t, err)
	after, err := a.metadata()
	must(t, err)
	if after.Highest != 102 || after.Active == before.Active || after.Previous != before.Active {
		t.Fatal("bad update record")
	}
	if _, err = a.maintenance("rollback", ""); err == nil {
		t.Fatal("stale executable rolled back a newer installation")
	}
	a = a.at(after.Active)
	if _, err = a.maintenance("upgrade", first); err == nil {
		t.Fatal("implicit rollback")
	}
	must(t, a.link(before.Active))
	must(t, a.recoverLink(after))
	target, err := os.Readlink(a.path("current"))
	must(t, err)
	if target != filepath.Join("releases", after.Active) {
		t.Fatal("incomplete switch persisted")
	}
	_, err = a.maintenance("rollback", "")
	must(t, err)
	floor, err := a.metadata()
	must(t, err)
	if floor.Highest != 102 || floor.Active != before.Active {
		t.Fatal("rollback lost high water")
	}
	a = a.at(floor.Active)
	_, err = a.maintenance("uninstall", "")
	must(t, err)
	_, err = install(first, a.root, pin)
	must(t, err)
	b, err := os.ReadFile(sentinel)
	must(t, err)
	if string(b) != "never restore an old authority" {
		t.Fatal("state replaced")
	}
}

func TestDetachedUpgradeRecovery(t *testing.T) {
	a, key, _, _ := installed(t)
	info, err := a.metadata()
	must(t, err)
	stage := fixture(t, filepath.Dir(key), key, "102", platform())
	m, err := a.stage(stage, info.Pin)
	must(t, err)
	s, err := lock(a.path("admin.lock"))
	must(t, err)
	must(t, a.link(releaseID(m)))
	want := filepath.Join("releases", releaseID(m))
	dest, err := a.reconcile(&info, want)
	must(t, err)
	if dest != want {
		t.Fatal("live upgrade interrupted")
	}
	must(t, s.Close())
	dest, err = a.reconcile(&info, want)
	must(t, err)
	if dest != filepath.Join("releases", info.Active) {
		t.Fatal("abandoned upgrade committed")
	}
}

func TestServiceDefinition(t *testing.T) {
	a := app{root: "/private/studio pilot"}
	for _, osName := range []string{"linux", "darwin"} {
		name, service, err := a.definition(osName, 501)
		must(t, err)
		if !strings.HasPrefix(name, "org.clusterpilot.node.") ||
			!strings.Contains(service, "/private/studio pilot/cpilot") ||
			strings.Contains(service, "device") || strings.Contains(service, "key") && osName == "linux" {
			t.Fatal("unexpected service definition")
		}
		for _, path := range []string{"/unit\n[Install]", "/with$VAR", "/with%u", "/with<xml", "/a/../unit", "foo"} {
			if _, _, err := (app{root: path}).definition(osName, 501); err == nil {
				t.Fatal("unsafe service path accepted")
			}
		}
	}
}

func TestColdDiscoveryOnlyRetriesIsolatedClients(t *testing.T) {
	now := time.Unix(1500, 0)
	var d coldDiscovery
	var s snapshot
	s.Plan.Devices = []device{{ID: "one"}, {ID: "two"}}
	h := head{Version: 1, Digest: "decision"}
	p := profile{Peers: []string{"tcp://192.168.86.1:20110"}}
	if d.due(now, s, p) || !d.due(now.Add(10*time.Second), s, p) {
		t.Fatal("no startup grace")
	}
	p.Publisher = true
	if d.due(now.Add(time.Minute), s, p) {
		t.Fatal("publisher interrupted")
	}
	p.Publisher = false
	p.Listen = "192.168.86.1:20110"
	if d.due(now.Add(time.Minute), s, p) {
		t.Fatal("listener interrupted")
	}
	disconnected := observation{h, 1500, []string{}, []string{}}
	for i := 0; i < 4; i++ {
		if d.observe(now, h, disconnected, false) {
			t.Fatal("restarted during total outage")
		}
	}
	empty := observation{h, 1500, []string{"relay"}, []string{}}
	if d.observe(now, h, empty, false) || d.observe(now, h, empty, false) || d.observe(now, head{}, empty, false) {
		t.Fatal("unconfirmed observation")
	}
	for i := 0; i < 12; i++ {
		if d.observe(now, h, empty, false) != (i == 2 || i == 5) {
			t.Fatal("unbounded or missing recovery")
		}
	}
	d = coldDiscovery{}
	d.observe(now, h, observation{h, 1500, []string{"relay"}, []string{"other"}}, false)
	for i := 0; i < 5; i++ {
		if d.observe(now, h, empty, false) {
			t.Fatal("unrelated path interrupted")
		}
	}
}

func TestUntrustedPayloadCannotRun(t *testing.T) {
	a, key, _, _ := installed(t)
	root := filepath.Dir(key)
	src := fixture(t, root, key, "102", platform())
	marker := filepath.Join(root, "triggered")
	must(t, write(filepath.Join(src, "easytier-cli"), []byte("#!/bin/sh\ntouch '"+marker+"'\n"), 0700))
	if _, err := a.maintenance("upgrade", src); err == nil || exists(marker) {
		t.Fatal("unverified executable")
	}
	outer := filepath.Join(root, "outside")
	must(t, os.Rename(filepath.Join(src, "GUIDE.txt"), outer))
	must(t, os.Symlink(outer, filepath.Join(src, "GUIDE.txt")))
	if _, err := readFile(filepath.Join(src, "GUIDE.txt"), 2048); err == nil {
		t.Fatal("followed payload symlink")
	}
	sig := fixture(t, root, key, "103", platform())
	var envelope signed
	path := filepath.Join(sig, manifestFile)
	must(t, load(path, &envelope))
	envelope.Manifest.Serial = 104
	must(t, save(path, envelope))
	if _, err := a.maintenance("upgrade", sig); err == nil {
		t.Fatal("accepted edited manifest")
	}
	fake := filepath.Join(root, "other-key")
	_, err := generateSigningKey(fake)
	must(t, err)
	if _, err = a.maintenance("upgrade", fixture(t, root, fake, "105", platform())); err == nil {
		t.Fatal("issuer changed")
	}
	lockFile, err := lock(a.path("admin.lock"))
	must(t, err)
	defer lockFile.Close()
	if _, err = a.maintenance("rollback", ""); err != errBusy {
		t.Fatal("concurrent update was not rejected")
	}
}

func TestFailedHealthRestoresOldVersion(t *testing.T) {
	a, key, _, _ := installed(t)
	initial, err := a.metadata()
	must(t, err)
	stage := fixture(t, filepath.Dir(key), key, "108", platform())
	m, err := verifyRelease(stage, initial.Pin, "")
	must(t, err)
	service, err := lock(a.path("service.lock"))
	must(t, err)
	defer service.Close()
	// Simulate the supervisor reporting a genuine startup failure, then
	// the original version reporting healthy after the atomic rollback.
	done := make(chan error, 1)
	go func() {
		for _, report := range []health{{State: "failed", ReleaseID: releaseID(m)}, {State: "ready", ReleaseID: initial.Active}} {
			until := time.Now().Add(3 * time.Second)
			for {
				actual, _ := os.Readlink(a.path("current"))
				if filepath.Base(actual) == report.ReleaseID {
					break
				}
				if time.Now().After(until) {
					done <- os.ErrDeadlineExceeded
					return
				}
				time.Sleep(10 * time.Millisecond)
			}
			report.Checked = time.Now().Unix()
			if err := save(a.path("service.json"), report); err != nil {
				done <- err
				return
			}
		}
		done <- nil
	}()
	if _, err = a.maintenance("upgrade", stage); err == nil || !strings.Contains(err.Error(), "restored previous release") {
		t.Fatalf("no recovery: %v", err)
	}
	must(t, <-done)
	got, err := a.metadata()
	must(t, err)
	if got != initial {
		t.Fatal("failed release was committed")
	}
}

func TestNativeRulesExpireAndLimitBothDirections(t *testing.T) {
	now := time.Unix(100, 0)
	cfg := config{Instance: "one", IP: "10.19.21.1", Sync: 17770}
	allowed := []source{{"10.19.21.2", 121}, {"10.19.21.3", 101}, {"10.19.21.4", 109}}
	batch, expected, err := filterBatch(cfg, "test", allowed, now, true)
	must(t, err)
	for _, piece := range []string{"ip saddr @peers tcp dport 17770", "ip saddr @peers meta l4proto tcp ct direction reply ct state established", "10.19.21.2 timeout 15s", "10.19.21.4 timeout 8s"} {
		if !strings.Contains(batch, piece) {
			t.Fatalf("missing %q", piece)
		}
	}
	if strings.Contains(batch, "10.19.21.3") || len(expected) != 2 {
		t.Fatal("grant overrun")
	}
	if _, _, err = filterBatch(cfg, "test", []source{{"10.0.0.2\ninvalid", 999}}, now, true); err == nil {
		t.Fatal("non-address accepted")
	}
	if _, _, err = filterBatch(cfg, "test", []source{{"198.51.100.1", 999}}, now, true); err == nil {
		t.Fatal("public address accepted")
	}
}

func TestProfileDoesNotSendSecretsToStatus(t *testing.T) {
	a, _, _, _ := installed(t)
	m, err := a.selfReportForTest()
	must(t, err)
	raw, err := json.Marshal(m)
	must(t, err)
	if strings.Contains(string(raw), "key") || m["state"] != "installed" {
		t.Fatal("unexpected installation details")
	}
}
func (a app) selfReportForTest() (report, error) {
	i, e := a.metadata()
	if e != nil {
		return nil, e
	}
	m, e := a.check(i.Pin)
	if e != nil {
		return nil, e
	}
	return a.status(m)
}
