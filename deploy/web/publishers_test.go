package main

import (
	"bytes"
	"crypto/ecdh"
	"crypto/ed25519"
	"crypto/rand"
	"encoding/base64"
	"encoding/json"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"clusterpilot/web/internal/admission"
	"clusterpilot/web/mesh"
)

func publisherIdentity() (string, string, ed25519.PrivateKey) {
	pub, key, _ := ed25519.GenerateKey(nil)
	deliver, _ := ecdh.X25519().GenerateKey(rand.Reader)
	code := mesh.PublisherCodePrefix + base64.RawURLEncoding.EncodeToString(append(pub, deliver.PublicKey().Bytes()...))
	_, _, id := mesh.PublisherKeys(code)
	return code, id, key
}

func publisherHarness(t *testing.T) (harness, []byte) {
	t.Helper()
	h := makeNet(t)
	dir := t.TempDir()
	n := h.g.network
	disk, feed := filepath.Join(dir, "publishers"), filepath.Join(dir, "approved.signed")
	n.admissionFile = filepath.Join(dir, "approval")
	now := time.Now()
	p := admission.Policy{Network: "test", Version: 21, Issued: now.Unix() - 10, Expires: now.Unix() + 3600, Members: []admission.Member{{ID: "trial", Public: bytes.Repeat([]byte{9}, 32), Created: now.Unix() - 42, Expiry: now.Unix() + 7200}}}
	_, key, _ := ed25519.GenerateKey(nil)
	raw := []byte(marshal(admission.Signed{Policy: p, Signature: ed25519.Sign(key, append([]byte("clusterpilot membership v1\x00"), marshal(p)...))}))
	for file, body := range map[string]string{
		disk: `{"revision":1,"entries":[],"changes":[]}`, feed: string(raw),
		n.admissionFile: marshal(admissionView{State: "running", Observed: now.UnixMilli(), Generation: p.Version, Expires: p.Expires * 1000}),
	} {
		if err := os.WriteFile(file, []byte(body), 0600); err != nil {
			t.Fatal(err)
		}
	}
	n.publisher = loadPublishers(disk, feed)
	if n.publisher == nil {
		t.Fatal("empty roster")
	}
	return h, raw
}

func newEntry(revision uint64, code, host, name string) string {
	return marshal(map[string]any{"code": code, "host": host, "name": name, "revision": revision})
}
func modeAction(revision uint64, id, action string) string {
	return marshal(map[string]any{"id": id, "revision": revision, "action": action})
}

func TestPublisherOwnerAndTwoDevices(t *testing.T) {
	h, _ := publisherHarness(t)
	code, id, _ := publisherIdentity()
	other, second, _ := publisherIdentity()
	add := newEntry(1, code, "Mac", "常开 Mac")
	call := func(path, body string, want int) string { return h.call(t, path, body, h.login, origin, want) }
	for _, path := range []string{publishersPath, enrollPublisherPath, decidePublisherPath} {
		h.call(t, path, "{}", "", origin, 401)
		h.call(t, path, "{}", h.login, "https://different.invalid", 403)
		h.call(t, path, "{}", h.login, "", 403)
		h.call(t, path+"?next=true", "{}", h.login, origin, 403)
		call(path, `{"revision":1,"revision":1}`, 400)
	}
	for _, cmd := range []string{
		newEntry(1, code, "B", "测试"), newEntry(1, code+"=", "Mac", "测试"), newEntry(1, code, "Mac", "<script>"),
		newEntry(1, code, "Mac", " "), newEntry(1, code, "Mac", strings.Repeat("机", 33)),
		strings.Replace(add, "revision", "Revision", 1), strings.Replace(add, "{", `{"authorized":true,`, 1)} {
		call(enrollPublisherPath, cmd, 400)
	}
	user := &h.g.sessions.state.Browsers[0]
	until := user.verifiedUntil
	user.verifiedUntil = time.Time{}
	call(enrollPublisherPath, add, 403)
	call(publishersPath, "{}", 200)
	user.verifiedUntil = until
	result := call(enrollPublisherPath, add, 200)
	if strings.Contains(result, code) || strings.Contains(result, "browserId") || !strings.Contains(result, `"mode":"registered"`) {
		t.Fatal("unexpected roster")
	}
	call(enrollPublisherPath, add, 409)
	call(enrollPublisherPath, newEntry(2, other, "Mac", "MacBook"), 409)
	call(enrollPublisherPath, newEntry(2, other, "personal", "常开 Mac"), 409)
	call(enrollPublisherPath, newEntry(2, other, "personal", "MacBook"), 200)
	call(decidePublisherPath, modeAction(2, id, "enable"), 409)
	call(decidePublisherPath, modeAction(3, id, "enable"), 200)
	call(decidePublisherPath, modeAction(4, second, "enable"), 200)
	call(decidePublisherPath, modeAction(5, second, "pause"), 200)
	call(decidePublisherPath, modeAction(6, second, "enable"), 200)
	call(decidePublisherPath, modeAction(7, second, "retire"), 200)
	call(decidePublisherPath, modeAction(8, second, "enable"), 409)
	call(enrollPublisherPath, newEntry(8, other, "personal", "换名字"), 409)
	p := h.g.network.publisher
	disk := loadPublishers(p.file, p.feed)
	if disk == nil || disk.registry.Revision != 8 || disk.registry.Entries[0].Mode != "enabled" || disk.registry.Entries[1].Mode != "retired" || len(disk.reports) != 0 {
		t.Fatal("independent device lifecycle")
	}
	if h.g.network.current().Policy != mesh.Initial() {
		t.Fatal("unrelated decision changed")
	}
	disk.registry.Entries[1].Mode = "enabled"
	if os.WriteFile(p.file, []byte(marshal(disk.registry)), 0600) != nil || loadPublishers(p.file, p.feed) != nil {
		t.Fatal("inconsistent history")
	}
	h.g.network.publisher = nil
	call(publishersPath, "{}", 503)
	call(statusPath, "{}", 200)
}

func TestPublisherReportAndRemoval(t *testing.T) {
	h, raw := publisherHarness(t)
	code, id, key := publisherIdentity()
	n := h.g.network
	h.call(t, enrollPublisherPath, newEntry(1, code, "Mac", "常开 Mac"), h.login, origin, 200)
	at := time.Now()
	r := mesh.PublicationReport{Boot: n.boot, ID: id, At: at.UnixMilli(), State: "pending"}
	submit := func(want int) mesh.PublisherReply {
		t.Helper()
		var result mesh.PublisherReply
		body := h.call(t, mesh.PublisherEndpoint, marshal(r.Sign(key)), "", "", want)
		if want == 200 && json.Unmarshal([]byte(body), &result) != nil {
			t.Fatal("bad reply")
		}
		return result
	}
	packet := marshal(r.Sign(key))
	h.call(t, mesh.PublisherEndpoint, packet, h.login, "", 404)
	h.call(t, mesh.PublisherEndpoint, packet, "", origin, 404)
	h.call(t, mesh.Endpoint, packet, "", "", 403)
	h.call(t, mesh.PublisherEndpoint, marshal(r.Sign(h.keys["Mac"])), "", "", 403)
	if v := submit(200); v.Action != "registered" || v.Publication != nil {
		t.Fatal("unapproved publication")
	}
	submit(403)
	h.call(t, decidePublisherPath, modeAction(2, id, "enable"), h.login, origin, 200)
	r.At++
	if v := submit(200); v.Action != "enabled" || !bytes.Equal(v.Publication, raw) {
		t.Fatal("missing approval")
	}
	r.At++
	r.Revision = 3
	r.Generation = 21
	r.State = "running"
	r.Digest = mesh.PublicationHash([]byte("another decision"))
	submit(200)
	if len(n.view(at).Publishers) != 2 {
		t.Fatal("wrong record counted")
	}
	r.At++
	r.Digest = mesh.PublicationHash(raw)
	submit(200)
	v := n.view(at)
	if len(v.Publishers) != 3 || v.Publishers[2] != id || v.PublisherDevices.Devices[0].State != "running" {
		t.Fatal("unconfirmed")
	}
	for _, s := range []string{code, r.Digest, "signature", "browserId", "pubkey", "private", "trial"} {
		if strings.Contains(marshal(v), s) {
			t.Fatal("private detail")
		}
	}
	b := n.assess(v, "B", at)
	contains := func(v removal, reason string) bool { return strings.Contains(marshal(v), reason) }
	if contains(b, "no_independent_publisher") || !contains(b, "cold_start_after_exit") || b.CanRemove ||
		!contains(preview(v, "Mac"), "publisher_on_member") || !contains(preview(v, "D"), "publisher_relay_dependency") {
		t.Fatal("removal dependencies")
	}
	later := at.Add(46 * time.Second)
	fresh := *v.StandbyAdmission
	fresh.Observed = later.UnixMilli()
	if os.WriteFile(n.admissionFile, []byte(marshal(fresh)), 0600) != nil {
		t.Fatal("status")
	}
	s := n.view(later)
	if s.PublisherDevices.Devices[0].State != "stale" || !contains(n.assess(s, "B", later), "no_independent_publisher") {
		t.Fatal("stale evidence")
	}
	fresh.Observed = at.UnixMilli()
	fresh.State = "blocked"
	if os.WriteFile(n.admissionFile, []byte(marshal(fresh)), 0600) != nil {
		t.Fatal("status")
	}
	r.At++
	if v := submit(200); v.Action != "blocked" || len(v.Publication) > 0 {
		t.Fatal("blocked record served")
	}
	h.call(t, decidePublisherPath, modeAction(3, id, "pause"), h.login, origin, 200)
	r.At++
	if v := submit(200); v.Action != "paused" || v.Publication != nil {
		t.Fatal("decision not applied")
	}
	r.At++
	r.Revision = 4
	r.Digest = ""
	r.Generation = 0
	r.State = "stopped"
	submit(200)
	if contains(preview(n.view(at), "Mac"), "publisher_on_member") {
		t.Fatal("stopped member")
	}
	r.At++
	r.Boot = "unrelated"
	submit(403)
	r.Boot = n.boot
	r.At = at.Add(time.Minute).UnixMilli()
	submit(403)
}

func TestRegistryRotationAndConcurrentOwnerActions(t *testing.T) {
	h, _ := publisherHarness(t)
	n := h.g.network
	code, id, _ := publisherIdentity()
	h.call(t, enrollPublisherPath, newEntry(1, code, "Mac", "常开 Mac"), h.login, origin, 200)
	h.call(t, decidePublisherPath, modeAction(2, id, "enable"), h.login, origin, 200)
	out := make(chan int, 12)
	for j := 0; j < cap(out); j++ {
		go func() {
			_, status := h.g.networkAction(netInput{id: id, action: "pause", revision: 3}, h.login, decidePublisherPath)
			out <- status
		}()
	}
	applied := 0
	for j := 0; j < cap(out); j++ {
		switch <-out {
		case 200:
			applied++
		case 409:
		default:
			t.Fatal("unexpected status")
		}
	}
	if applied != 1 {
		t.Fatal("conflicting decisions committed")
	}
	p := n.publisher
	for v := uint64(4); v < 76; v++ {
		op := "enable"
		if v%2 != 0 {
			op = "pause"
		}
		h.call(t, decidePublisherPath, modeAction(v, id, op), h.login, origin, 200)
	}
	reload := loadPublishers(p.file, p.feed)
	if reload == nil || reload.registry.Revision != 76 || len(reload.registry.Changes) != 64 || reload.registry.Entries[0].Mode != "paused" {
		t.Fatal("rotated history")
	}
	if err := os.Chmod(p.file, 0644); err != nil || loadPublishers(p.file, p.feed) != nil {
		t.Fatal("unexpected access mode")
	}
	if err := os.Remove(p.file); err != nil {
		t.Fatal(err)
	}
	if err := os.Symlink(p.feed, p.file); err != nil || loadPublishers(p.file, p.feed) != nil {
		t.Fatal("symlink")
	}
}

func TestPublisherEvidenceDeadlineAndProjection(t *testing.T) {
	h, raw := publisherHarness(t)
	code, id, key := publisherIdentity()
	n := h.g.network
	h.call(t, enrollPublisherPath, newEntry(1, code, "Mac", "常开 Mac"), h.login, origin, 200)
	h.call(t, decidePublisherPath, modeAction(2, id, "enable"), h.login, origin, 200)
	at := time.Now()
	r := mesh.PublicationReport{ID: id, Boot: n.boot, Revision: 3, At: at.UnixMilli(), Generation: 21, State: "running", Digest: mesh.PublicationHash(raw)}
	if _, ok := n.publisherExchange(r.Sign(key), at); !ok {
		t.Fatal("publisher report refused")
	}
	later := at.Add(33 * time.Second)
	a := readAdmission(n.admissionFile, at)
	a.Observed = later.UnixMilli()
	if os.WriteFile(n.admissionFile, []byte(marshal(a)), 0600) != nil {
		t.Fatal("write")
	}
	view := n.view(later)
	b := n.assess(view, "B", later)
	if b.ValidUntil != r.At+mesh.PublisherFresh.Milliseconds() {
		t.Fatal("preview outlived publisher")
	}
	if os.WriteFile(n.publisher.feed, bytes.Replace(raw, []byte(`"signature":`), []byte(`"secret":"hidden","signature":`), 1), 0600) != nil {
		t.Fatal("write")
	}
	if n.publisher.publication(a) != nil {
		t.Fatal("unexpected fields passed projection")
	}
	after := n.view(later)
	if n.assess(after, "B", later).Evidence == b.Evidence || len(after.Publishers) != 2 {
		t.Fatal("lost evidence did not invalidate preview")
	}
	r.At = later.UnixMilli()
	next, ok := n.publisherExchange(r.Sign(key), later)
	if !ok || next.Action != "unavailable" || next.Publication != nil {
		t.Fatal("bad projection served")
	}
}
