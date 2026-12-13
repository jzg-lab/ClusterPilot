package main

import (
	"bytes"
	"crypto/ed25519"
	"crypto/rand"
	"encoding/json"
	"net"
	"os"
	"os/exec"
	"path/filepath"
	"testing"
	"time"

	"clusterpilot/web/internal/admission"
	"clusterpilot/web/mesh"
)

func testRole(t *testing.T) (identity, localRole, ed25519.PrivateKey) {
	t.Helper()
	seed := make([]byte, 64)
	rand.Read(seed)
	i, ok := credentials(seed)
	if !ok {
		t.Fatal("identity")
	}
	pin, signer, _ := ed25519.GenerateKey(nil)
	a := admission.Assignment{ID: i.id, Revision: 3, Network: "cp-lab-" + i.id, Authority: rand.Text(), Pin: pin, Address: "10.198.31.239", Relay: "127.0.0.1:27462", Issued: time.Now().Unix()}
	local := make([]byte, 32)
	rand.Read(local)
	return i, localRole{a, local}, signer
}
func sample(role localRole, key ed25519.PrivateKey, version uint64, expire int64) []byte {
	now := time.Now().Unix()
	pub, _, _ := ed25519.GenerateKey(nil)
	p := admission.Policy{Network: role.Assignment.Network, Version: version, Issued: now - 2, Expires: expire, Members: []admission.Member{{ID: "test", Public: pub, Created: now - 4, Expiry: expire + 600}}}
	raw, _ := json.Marshal(p)
	out, _ := json.Marshal(admission.Signed{Policy: p, Signature: ed25519.Sign(key, append([]byte("clusterpilot membership v1\x00"), raw...))})
	return out
}
func TestSealedToOnlyOneDevice(t *testing.T) {
	i, r, _ := testRole(t)
	other, _, _ := testRole(t)
	a := r.Assignment
	v := a.Seal(i.code)
	if len(v) == 0 || bytes.Contains(v, []byte(a.Authority)) || a.Seal(other.code) != nil {
		t.Fatal("recipient")
	}
	out, ok := admission.Open(v, i.receiver, i.code, time.Now())
	if !ok || out.ID != i.id || out.Authority != a.Authority || !bytes.Equal(out.Pin, a.Pin) {
		t.Fatal("delivery")
	}
	if _, ok := admission.Open(v, other.receiver, other.code, time.Now()); ok {
		t.Fatal("wrong device")
	}
	if _, ok := admission.Open(v, i.receiver, i.code, time.Now().Add(121*time.Second)); ok {
		t.Fatal("late handoff")
	}
	v[len(v)-1] ^= 1
	if _, ok := admission.Open(v, i.receiver, i.code, time.Now()); ok {
		t.Fatal("modified handoff")
	}
}
func TestDecisionSurvivesRestart(t *testing.T) {
	i, r, key := testRole(t)
	dir := t.TempDir()
	now := time.Now()
	d := decision{ID: i.id, Action: "pending", Revision: 3}
	reply := mesh.PublisherReply{ID: i.id, Action: "enabled", Revision: 3, Publication: sample(r, key, 5, now.Unix()+60)}
	active, ok := d.next(reply, r.Assignment, now)
	if !ok || !active.save(dir, i.signer) {
		t.Fatal("acceptance")
	}
	if _, ok := d.next(reply, r.Assignment, now.Add(61*time.Second)); ok {
		t.Fatal("expired")
	}
	if out, ok := i.load(dir); !ok || out != active {
		t.Fatal("offline restart")
	}
	blocked, ok := active.next(mesh.PublisherReply{ID: i.id, Action: "blocked", Revision: 3}, r.Assignment, now)
	if !ok {
		t.Fatal("block")
	}
	if _, ok := blocked.next(reply, r.Assignment, now); ok {
		t.Fatal("old lease after block")
	}
	for _, bad := range [][]byte{sample(r, key, 4, now.Unix()+60), sample(r, key, 5, now.Unix()+78), sample(r, key, 6, now.Unix()+604800), bytes.Replace(reply.Publication, []byte("test"), []byte("other"), 1),
		bytes.Replace(reply.Publication, []byte(`"signature":`), []byte(`"secret":"no","signature":`), 1)} {
		v := reply
		v.Publication = bad
		if _, ok := active.next(v, r.Assignment, now); ok {
			t.Fatal("accepted conflicting or out-of-policy decision")
		}
	}
	paused, ok := active.next(mesh.PublisherReply{ID: i.id, Action: "paused", Revision: 4}, r.Assignment, now)
	if !ok || !paused.save(dir, i.signer) {
		t.Fatal("pause")
	}
	restored, ok := i.load(dir)
	if !ok || restored != paused {
		t.Fatal("lost pause")
	}
	if _, ok := restored.next(reply, r.Assignment, now); ok {
		t.Fatal("older reply")
	}
	reply.Revision = 4
	if _, ok := restored.next(reply, r.Assignment, now); ok {
		t.Fatal("same revision")
	}
	reply.Revision = 5
	resumed, ok := restored.next(reply, r.Assignment, now)
	if !ok {
		t.Fatal("resume")
	}
	retired, ok := resumed.next(mesh.PublisherReply{ID: i.id, Action: "retired", Revision: 6}, r.Assignment, now)
	if !ok || !retired.save(dir, i.signer) {
		t.Fatal("retire")
	}
	reply.Revision = 7
	if _, ok := retired.next(reply, r.Assignment, now); ok {
		t.Fatal("retirement reversed")
	}
	path := filepath.Join(dir, "decision.json")
	if !atomic(path, bytes.Replace(small(path), []byte("retired"), []byte("enabled"), 1)) {
		t.Fatal("fixture")
	}
	if _, ok := i.load(dir); ok {
		t.Fatal("unverified offline decision")
	}
}
func localAddress(t *testing.T) string {
	t.Helper()
	listener, e := net.Listen("tcp4", "127.0.0.1:0")
	if e != nil {
		t.Fatal(e)
	}
	defer listener.Close()
	return listener.Addr().String()
}

func TestRealPublisherOffline(t *testing.T) {
	if os.Getenv("CP_PUBLISHER_LAB") != "1" {
		t.Skip("isolated EasyTier integration")
	}
	dir := labPublisherDir(t)
	testIndependentPublishers(t, dir)
}

func labPublisherDir(t *testing.T) string {
	t.Helper()
	dir := t.TempDir()
	if os.Chmod(dir, 0700) != nil {
		t.Fatal("mode")
	}
	for _, n := range []string{"easytier-core", "easytier-cli", "clusterpilot-membership"} {
		src := filepath.Join(os.Getenv("EASYTIER_BIN"), n)
		if n == "clusterpilot-membership" {
			src = os.Getenv("CP_MEMBERSHIP")
		}
		if !filepath.IsAbs(src) || os.Symlink(src, filepath.Join(dir, n)) != nil {
			t.Fatal(n)
		}
	}
	return dir
}

func testIndependentPublishers(t *testing.T, dir string) {
	t.Helper()
	i, role, s := testRole(t)
	role.Assignment.Relay = localAddress(t)
	relay := exec.Command(filepath.Join(dir, "easytier-core"), "--network-name", "independent-"+i.id,
		"--instance-name", "test-relay-"+i.id, "--hostname", "CP-D", "--no-tun", "--secure-mode", "true",
		"--private-mode", "false", "--disable-upnp", "--disable-udp-hole-punching", "--disable-tcp-hole-punching",
		"--disable-ipv6", "--disable-p2p", "--stun-servers", "--stun-servers-v6", "--accept-dns", "false",
		"--rpc-portal", localAddress(t), "--listeners", "tcp://"+role.Assignment.Relay, "--relay-network-whitelist", role.Assignment.Network,
		"--foreign-relay-bps-limit", "1048576", "--disable-kcp-input", "--disable-quic-input", "--disable-relay-kcp")
	relay.Env = []string{"PATH=/usr/bin:/bin", "HOME=" + dir, "ET_NETWORK_SECRET=" + rand.Text()}
	relay.Dir = dir
	if relay.Start() != nil {
		t.Fatal("relay")
	}
	defer func() { _ = relay.Process.Kill(); _ = relay.Wait() }()
	expire := time.Now().Unix() + 25
	raw := sample(role, s, 2, expire)
	d := decision{ID: i.id, Revision: 3, Generation: 2, Action: "enabled", Hash: mesh.PublicationHash(raw)}
	r := runner{dir: dir, role: role}
	defer r.stop()
	if !r.accept(d, raw) || !d.save(dir, i.signer) {
		t.Fatal("Rust rejected initial signed public set")
	}
	for n := 0; n < 2; n++ {
		restored, ok := i.load(dir)
		if !ok || !r.start(restored) {
			t.Fatalf("offline start %d", n)
		}
		end := time.Now().Add(9 * time.Second)
		state := ""
		for time.Now().Before(end) {
			if !r.alive() || !r.guard(d) {
				t.Fatal("guard failed")
			}
			state = r.health(d)
			if state == "running" {
				break
			}
			time.Sleep(300 * time.Millisecond)
		}
		if state != "running" {
			t.Fatalf("runtime %d %s", n, state)
		}
		t.Log("local identity, direct D connector and accepted metadata confirmed", n)
		if n == 0 {
			// A second personal device has a distinct report identity, local
			// network key, trusted contact, private directory and reserved address.
			second, role2, _ := testRole(t)
			role2.Assignment = role.Assignment
			role2.Assignment.ID = second.id
			role2.Assignment.Address = "10.198.31.238"
			peer := runner{dir: labPublisherDir(t), role: role2}
			defer peer.stop()
			peerDecision := d
			peerDecision.ID = second.id
			if peer.rpc() == r.rpc() || peerDecision.ID == d.ID || bytes.Equal(peer.role.Local, r.role.Local) ||
				!peer.accept(peerDecision, raw) || !peerDecision.save(peer.dir, second.signer) || !peer.start(peerDecision) {
				t.Fatal("second publisher bootstrap")
			}
			until := time.Now().Add(6 * time.Second)
			for peer.health(peerDecision) != "running" {
				if !peer.alive() || time.Now().After(until) {
					t.Fatal("second publisher did not connect")
				}
				time.Sleep(200 * time.Millisecond)
			}
			if r.health(d) != "running" {
				t.Fatal("losing first device when second joined")
			}
			r.stop()
			if !peer.guard(peerDecision) || peer.health(peerDecision) != "running" {
				t.Fatal("second device depended on first")
			}
			t.Log("independent personal publisher stayed up after the first one left")
			peer.stop()
		}
	}
	select {
	case <-r.wait:
		if time.Now().Unix() < expire || r.start(d) {
			t.Fatal("incorrect expiry")
		}
	case <-time.After(time.Until(time.Unix(expire+2, 0))):
		t.Fatal("publisher outlived approval")
	}
}
