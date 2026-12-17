package main

import (
	"context"
	"encoding/json"
	"errors"
	"os"
	"path/filepath"
	"reflect"
	"strconv"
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

func TestAutomaticRenewalRequiresLiveManagerAndBacksOff(t *testing.T) {
	now := time.Now().Unix()
	window := int64(renewalWindow.Seconds())
	if !renewalDue(now+window, now) || renewalDue(now+window+1, now) || renewalDue(now, now) || renewalDue(now-1, now) {
		t.Fatal("renewal status and scheduler disagree at the deadline boundary")
	}
	s := snapshot{}
	s.Status.Live, s.Status.Enrolled, s.Status.Device = true, true, "manager"
	s.Status.Head = head{Version: 1, Digest: "test-head"}
	s.Plan.Expires = now + int64(renewalWindow.Seconds())
	s.Plan.Managers = []string{"manager", "peer"}
	if !renewalDeadline(s, now) {
		t.Fatal("eligible manager did not recognize renewal window")
	}
	s.Status.Device = "ordinary-member"
	if renewalDeadline(s, now) {
		t.Fatal("ordinary member initiated renewal")
	}
	s.Status.Device = "manager"
	s.Status.Live = false
	if renewalDeadline(s, now) {
		t.Fatal("expired network attempted to revive itself")
	}
	s.Status.Live = true
	s.Plan.Expires = now
	if renewalDeadline(s, now) {
		t.Fatal("expired decision attempted renewal")
	}
	for _, tc := range []struct {
		failures uint8
		want     time.Duration
	}{{0, time.Minute}, {1, time.Minute}, {2, 2 * time.Minute}, {8, 128 * time.Minute}, {20, 6 * time.Hour}} {
		if got := renewalBackoff(tc.failures); got != tc.want {
			t.Fatalf("backoff(%d) = %s, want %s", tc.failures, got, tc.want)
		}
	}
	failed := renewalAfterFailure(renewalRetry{Failures: 254}, now)
	if failed.Failures != 255 || failed.LastAttemptUnix != now || failed.RetryAtUnix != now+int64((6*time.Hour).Seconds()) {
		t.Fatalf("renewal retry did not saturate safely: %#v", failed)
	}
	failed = renewalAfterFailure(failed, now+1)
	if failed.Failures != 255 {
		t.Fatal("renewal failure counter wrapped")
	}
	s.Status.Live = true
	s.Plan.Expires = now + 3600
	retry := renewalRetry{LastHead: s.Status.Head.Digest, RetryAtUnix: now + 120}
	if renewalAttemptDue(s, retry, now) {
		t.Fatal("retry ran before its deadline")
	}
	if !renewalAttemptDue(s, renewalRetry{LastHead: "older-head"}, now) ||
		renewalAttemptDue(s, retry, now+60) || !renewalAttemptDue(s, retry, now+120) {
		t.Fatal("retry deadline was not respected")
	}
	s.Status.Live = false
	if renewalAttemptDue(s, retry, now+120) {
		t.Fatal("inactive publication was scheduled")
	}
}

func TestRenewalManagersUseStableBoundedJitter(t *testing.T) {
	first, err := renewalInitialDelay("manager-a", "head-v2")
	must(t, err)
	repeat, err := renewalInitialDelay("manager-a", "head-v2")
	must(t, err)
	other, err := renewalInitialDelay("manager-b", "head-v2")
	must(t, err)
	if first < time.Second || first > 300*time.Second || repeat != first || other < time.Second || other > 300*time.Second {
		t.Fatalf("unexpected manager renewal delays: %s, %s, %s", first, repeat, other)
	}
}

func TestAutomaticRenewalStatusDescribesActualEligibility(t *testing.T) {
	now := time.Now().Unix()
	a := app{root: t.TempDir()}
	status := report{
		"expires_unix": float64(now + 3600), "publication_valid": true,
		"device": "manager", "managers": []any{"manager", "peer"}, "enrolled": true,
		"head": report{"digest": "head-1"},
	}
	result, err := a.renewalStatus(status, false, now)
	must(t, err)
	if result["state"] != "manager_service_stopped" {
		t.Fatalf("stopped manager reported %v", result["state"])
	}
	result, err = a.renewalStatus(status, true, now)
	must(t, err)
	if result["state"] != "eligible_on_service_tick" {
		t.Fatalf("eligible manager reported %v", result["state"])
	}
	retry := renewalRetry{
		LastHead: "head-1", RetryAtUnix: now + 60, Failures: 2,
	}
	must(t, save(a.path("automatic-renewal.json"), retry))
	result, err = a.renewalStatus(status, true, now)
	must(t, err)
	if result["state"] != "retry_scheduled" || result["failures"] != uint8(2) {
		t.Fatalf("retry status = %#v", result)
	}
	if result["last_failure"] != nil {
		t.Fatalf("fresh retry state reported a failure: %#v", result)
	}
	retry.LastFailure = "proposal_or_quorum_failed"
	must(t, save(a.path("automatic-renewal.json"), retry))
	result, err = a.renewalStatus(status, true, now)
	must(t, err)
	if result["last_failure"] != "proposal_or_quorum_failed" {
		t.Fatalf("failure reason missing from status: %#v", result)
	}
	status["head"] = report{"digest": "head-2"}
	result, err = a.renewalStatus(status, true, now)
	must(t, err)
	if result["failures"] != nil || result["last_failure"] != nil || result["retry_at_unix"] != nil {
		t.Fatalf("old-head retry state leaked into current status: %#v", result)
	}
	status["head"] = report{"digest": "head-1"}
	status["device"] = "ordinary"
	result, err = a.renewalStatus(status, true, now)
	must(t, err)
	if result["state"] != "not_a_current_manager" {
		t.Fatalf("ordinary node reported %v", result["state"])
	}
	status["device"] = "manager"
	status["publication_valid"] = false
	result, err = a.renewalStatus(status, true, now)
	must(t, err)
	if result["state"] != "publication_expired_manual_recovery" {
		t.Fatalf("expired publication reported %v", result["state"])
	}
	status["publication_valid"] = true
	must(t, os.WriteFile(a.path("automatic-renewal.json"), []byte("invalid"), 0600))
	result, err = a.renewalStatus(status, true, now)
	must(t, err)
	if result["state"] != "renewal_state_unreadable" || result["last_failure"] != "renewal_state_unreadable" {
		t.Fatalf("corrupt renewal state was not surfaced: %#v", result)
	}
}

func TestNetworkCommandHonorsRenewalCancellation(t *testing.T) {
	root := t.TempDir()
	bin := filepath.Join(root, "bin")
	must(t, os.Mkdir(bin, 0700))
	command := filepath.Join(bin, "clusterpilot-network")
	must(t, os.WriteFile(command, []byte("#!/bin/sh\nexec /bin/sleep 30\n"), 0700))
	a := app{root: root, bin: bin}
	ctx, cancel := context.WithTimeout(context.Background(), 50*time.Millisecond)
	defer cancel()
	start := time.Now()
	_, err := a.callContext(ctx, root, "approve")
	if err == nil || !strings.HasPrefix(err.Error(), "timed out") {
		t.Fatalf("cancelled command returned %v", err)
	}
	if elapsed := time.Since(start); elapsed > time.Second {
		t.Fatalf("cancelled command took %s to exit", elapsed)
	}
}

func TestRenewalFailureClassesDoNotExposeCommandDetails(t *testing.T) {
	if renewalFailureClass(errBusy) != "maintenance_busy" ||
		renewalFailureClass(errors.New("timed out, inspect status before retrying")) != "operation_timed_out" ||
		renewalFailureClass(errors.New("secret path and arbitrary command output")) != "renewal_attempt_failed" {
		t.Fatal("renewal failure diagnostics were not reduced to bounded categories")
	}
}

func TestUnreadableRenewalStateIsPreservedBeforeReset(t *testing.T) {
	path := filepath.Join(t.TempDir(), "automatic-renewal.json")
	contents := []byte("not valid renewal state")
	must(t, os.WriteFile(path, contents, 0600))
	now := time.Unix(1_800_000_000, 123)
	must(t, quarantineRenewalState(path, now))
	if exists(path) {
		t.Fatal("unreadable state remained at the active path")
	}
	backup := path + ".corrupt-" + strconv.FormatInt(now.UnixNano(), 10)
	actual, err := os.ReadFile(backup)
	must(t, err)
	if string(actual) != string(contents) {
		t.Fatalf("quarantined state changed: %q", actual)
	}
}

func TestSnapshotDecodesSignedManagerAndExpiry(t *testing.T) {
	var s snapshot
	input := `{"plan":{"network":"lab","managers":["manager"],"expires_unix":123456},"status":{"head":{"version":2,"digest":"abc"},"device":"manager","enrolled":true,"publication_valid":true}}`
	if err := json.Unmarshal([]byte(input), &s); err != nil {
		t.Fatal(err)
	}
	if !s.manager() || s.Plan.Expires != 123456 || !renewalDeadline(s, 123000) {
		t.Fatalf("snapshot fields were not decoded: manager=%v expiry=%d", s.manager(), s.Plan.Expires)
	}
}

func TestNoTunProfileRemovesRetiredPeerForward(t *testing.T) {
	a := app{root: t.TempDir()}
	c := config{Name: "local", IP: "10.5.8.1", Sync: 17412, Forward: 17500, Loopback: true}
	s := snapshot{}
	s.Plan.Contacts = []struct{ ID, Endpoint string }{{"contact", "127.0.0.1:18000"}}
	s.Plan.Devices = []device{
		{ID: "local", IPv4: "10.5.8.1", Sync: "127.0.0.1:17412"},
		{ID: "contact", IPv4: "10.5.8.2", Sync: "127.0.0.1:17422"},
		{ID: "retired", IPv4: "10.5.8.3", Sync: "127.0.0.1:17432"},
	}
	before, err := a.profile(c, s)
	must(t, err)
	if len(before.Forwards) != 2 {
		t.Fatalf("initial sync forwarding = %#v", before.Forwards)
	}
	s.Plan.Devices = s.Plan.Devices[:2]
	after, err := a.profile(c, s)
	must(t, err)
	if len(after.Forwards) != 1 || before.digest() == after.digest() || strings.Contains(strings.Join(after.Forwards, " "), "10.5.8.3") {
		t.Fatalf("retired peer forwarding remained: %#v", after.Forwards)
	}
}

func TestAutomaticRenewalQuorumIntegration(t *testing.T) {
	root := os.Getenv("CPILOT_RENEWAL_TEST_ROOT")
	if root == "" {
		t.Skip("isolated multi-manager harness not configured")
	}
	a := app{root: root, bin: filepath.Join(root, "bin")}
	raw, err := a.call(a.netdir(), "snapshot")
	must(t, err)
	var before snapshot
	if err = json.Unmarshal(raw, &before); err != nil {
		t.Fatal(err)
	}
	if !renewalDeadline(before, time.Now().Unix()) {
		t.Fatal("fixture is not an eligible manager decision")
	}
	must(t, save(a.path("automatic-renewal.json"), renewalRetry{
		LastHead: before.Status.Head.Digest, RetryAtUnix: time.Now().Unix() - 1,
	}))
	if err = a.automaticRenewal(before); err != nil {
		t.Fatal(err)
	}
	var after snapshot
	raw, err = a.call(a.netdir(), "snapshot")
	must(t, err)
	must(t, json.Unmarshal(raw, &after))
	if after.Status.Head.Version != before.Status.Head.Version+1 ||
		after.Status.Head.Digest == before.Status.Head.Digest || after.Plan.Expires <= before.Plan.Expires {
		t.Fatalf("renewal did not commit a later signed decision: before=%d/%d after=%d/%d",
			before.Status.Head.Version, before.Plan.Expires, after.Status.Head.Version, after.Plan.Expires)
	}
	if !reflect.DeepEqual(before.Plan.Managers, after.Plan.Managers) ||
		!reflect.DeepEqual(before.Plan.Publishers, after.Plan.Publishers) ||
		!reflect.DeepEqual(before.Plan.Devices, after.Plan.Devices) {
		t.Fatal("renewal changed roles, membership or device credential deadlines")
	}
	if exists(a.path("automatic-renewal.json")) {
		t.Fatal("committed renewal left a retry pending")
	}
	events, err := os.ReadFile(a.path("events.jsonl"))
	must(t, err)
	if !strings.Contains(string(events), `"automatic_renewal_committed"`) {
		t.Fatalf("committed renewal was not audited: %s", events)
	}
}

func TestAutomaticRenewalWaitsForQuorum(t *testing.T) {
	root := os.Getenv("CPILOT_RENEWAL_TEST_ROOT")
	if root == "" {
		t.Skip("isolated multi-manager harness not configured")
	}
	a := app{root: root, bin: filepath.Join(root, "bin")}
	raw, err := a.call(a.netdir(), "snapshot")
	must(t, err)
	var before snapshot
	must(t, json.Unmarshal(raw, &before))
	if !renewalDeadline(before, time.Now().Unix()) {
		t.Fatal("fixture is not an eligible manager decision")
	}
	must(t, save(a.path("automatic-renewal.json"), renewalRetry{
		LastHead: before.Status.Head.Digest, RetryAtUnix: time.Now().Unix() - 1,
	}))
	if err = a.automaticRenewal(before); err == nil {
		t.Fatal("renewal succeeded without a manager majority")
	}
	raw, err = a.call(a.netdir(), "snapshot")
	must(t, err)
	var after snapshot
	must(t, json.Unmarshal(raw, &after))
	if after.Status.Head != before.Status.Head || after.Plan.Expires != before.Plan.Expires {
		t.Fatal("minority changed the signed decision")
	}
	var retry renewalRetry
	must(t, load(a.path("automatic-renewal.json"), &retry))
	if retry.LastHead != before.Status.Head.Digest || retry.Failures != 1 || retry.RetryAtUnix <= time.Now().Unix() {
		t.Fatalf("failed renewal did not back off: %#v", retry)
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
