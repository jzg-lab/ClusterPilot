package main

import (
	"bytes"
	"context"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"io"
	"net"
	"net/netip"
	"os"
	"os/exec"
	"path/filepath"
	"strconv"
	"time"

	"clusterpilot/web/internal/admission"
	"clusterpilot/web/mesh"
)

type receipt struct {
	Network string `json:"network"`
	Contact string `json:"contact"`
	Stage   string `json:"stage"`
	Version uint64 `json:"version"`
	Digest  string `json:"digest"`
	Active  int    `json:"active_members"`
	Stop    int64  `json:"stop_unix"`
}
type runner struct {
	dir    string
	role   localRole
	cmd    *exec.Cmd
	wait   chan struct{}
	cancel context.CancelFunc
	digest string
	stopAt int64
}

func (r *runner) store() string { return filepath.Join(r.dir, "accepted") }
func (r *runner) rpc() string {
	n := netip.MustParseAddr(r.role.Assignment.Address).As4()[3]
	return "127.0.0.1:" + strconv.Itoa(17462+int(n)-224)
}
func (r *runner) output(name string, stdin []byte, args ...string) []byte {
	ctx, cancel := context.WithTimeout(context.Background(), 1500*time.Millisecond)
	defer cancel()
	cmd := exec.CommandContext(ctx, filepath.Join(r.dir, name), args...)
	cmd.Dir = r.dir
	cmd.Env = []string{"PATH=/usr/bin:/bin", "LANG=C"}
	cmd.Stdin = bytes.NewReader(stdin)
	p, err := cmd.StdoutPipe()
	if err != nil || cmd.Start() != nil {
		return nil
	}
	raw, err := io.ReadAll(io.LimitReader(p, 131073))
	p.Close()
	if cmd.Wait() != nil || err != nil || len(raw) > 131072 {
		return nil
	}
	return raw
}
func (r *runner) verify(command string, stdin []byte, args ...string) receipt {
	raw := r.output("clusterpilot-membership", stdin, append([]string{command, r.store()}, args...)...)
	var info receipt
	if json.Unmarshal(raw, &info) != nil {
		return receipt{}
	}
	return info
}
func (r *runner) pin() bool {
	path := r.store()
	dir, e := os.Lstat(path)
	if e != nil || !dir.IsDir() || dir.Mode().Perm()&0077 != 0 {
		return false
	}
	if _, e = os.Lstat(filepath.Join(path, "signer.pk8")); !os.IsNotExist(e) {
		return false
	}
	var trust struct {
		Public  []byte `json:"public"`
		Network string `json:"network"`
		Contact string `json:"contact"`
	}
	a := r.role.Assignment
	return mesh.Decode(small(filepath.Join(path, "trust.json")), &trust) == nil && trust.Contact == a.ID &&
		trust.Network == a.Network && bytes.Equal(trust.Public, a.Pin)
}
func (r *runner) accept(next decision, raw []byte) bool {
	path := filepath.Join(r.dir, "next.signed")
	if !atomic(path, raw) {
		return false
	}
	defer os.Remove(path)
	var result receipt
	if _, err := os.Lstat(r.store()); os.IsNotExist(err) {
		pin := filepath.Join(r.dir, "public.key")
		if !atomic(pin, []byte(base64.StdEncoding.EncodeToString(r.role.Assignment.Pin))) {
			return false
		}
		result = r.verify("init", nil, r.role.Assignment.Network, next.ID, pin, path)
	} else {
		if !r.pin() {
			return false
		}
		result = r.verify("apply", nil, path)
	}
	return r.pin() && result.Version == next.Generation && result.Contact == next.ID && result.Active > 0
}
func (r *runner) guard(d decision) bool {
	if !r.pin() {
		return false
	}
	info := r.verify("guard", nil, r.digest)
	return info.Stage == "guarded" && info.Version == d.Generation && info.Active > 0 && info.Stop == r.stopAt && time.Now().Unix() < r.stopAt
}
func (r *runner) alive() bool {
	if r.cmd == nil {
		return false
	}
	select {
	case <-r.wait:
		return false
	default:
		return true
	}
}
func (r *runner) stop() {
	if r.cmd != nil {
		r.cancel()
		<-r.wait
		r.cmd = nil
	}
}
func (r *runner) start(d decision) bool {
	a := r.role.Assignment
	if d.Action != "enabled" || d.ID != a.ID || !r.pin() || r.cmd != nil {
		return false
	}
	raw := small(filepath.Join(r.store(), fmt.Sprintf("%020d.signed", d.Generation)))
	signed, ok := admission.Parse(raw)
	if !ok || signed.Policy.Network != a.Network || !signed.Verify(a.Pin, time.Now()) || mesh.PublicationHash(raw) != d.Hash {
		return false
	}
	info := r.verify("render", nil)
	if info.Stage != "rendered" || info.Active == 0 || info.Contact != d.ID || info.Version != d.Generation || info.Network != a.Network || info.Digest == "" {
		return false
	}
	r.digest = info.Digest
	r.stopAt = signed.Policy.Expires
	for _, member := range signed.Policy.Members {
		r.stopAt = min(member.Expiry, r.stopAt)
	}
	if !r.guard(d) {
		return false
	}
	// Refuse to start alongside an unrelated process on the reserved RPC.
	test, e := net.Listen("tcp4", r.rpc())
	if e != nil {
		return false
	}
	test.Close()
	duration := time.Until(time.Unix(r.stopAt, 0))
	if duration < time.Second {
		return false
	}
	ctx, cancel := context.WithTimeout(context.Background(), duration)
	cmd := exec.CommandContext(ctx, filepath.Join(r.dir, "easytier-core"),
		"--network-name", a.Network, "--instance-name", "cp-admission-"+d.ID, "--bind-device", "false", "--hostname", d.ID,
		"--no-tun", "--secure-mode", "true", "--private-mode", "true",
		"--disable-upnp", "--disable-udp-hole-punching", "--disable-tcp-hole-punching",
		"--disable-ipv6", "--disable-p2p", "--stun-servers", "--stun-servers-v6", "--accept-dns", "false",
		"--disable-kcp-input", "--disable-quic-input", "--disable-relay-kcp", "--disable-relay-quic",
		"--no-listener", "--ipv4", a.Address+"/24", "--rpc-portal", r.rpc(),
		"--rpc-portal-whitelist", "127.0.0.1/32", "--console-log-level", "error",
		"--tcp-whitelist", "0", "--udp-whitelist", "0", "--credential-file", filepath.Join(r.store(), "members.json"),
		"--peers", "tcp://"+a.Relay)
	cmd.Dir = r.dir
	cmd.Env = []string{"PATH=/usr/bin:/bin", "LANG=C", "HOME=" + r.dir, "ET_NETWORK_SECRET=" + a.Authority,
		"ET_LOCAL_PRIVATE_KEY=" + base64.StdEncoding.EncodeToString(r.role.Local)}
	if cmd.Start() != nil {
		cancel()
		return false
	}
	cmd.Env = nil
	done := make(chan struct{})
	r.cmd, r.wait, r.cancel = cmd, done, cancel
	go func() { _ = cmd.Wait(); close(done) }()
	return true
}

func (r *runner) cli(args ...string) []byte {
	return r.output("easytier-cli", nil, append([]string{"-p", r.rpc(), "-o", "json"}, args...)...)
}

// Health requires the actual local identity, a single direct D connector
// and a runtime metadata match. RPC cannot attest the remote public keys.
func (r *runner) health(d decision) string {
	if !r.alive() {
		return "fault"
	}
	a := r.role.Assignment
	var links []struct {
		URL struct {
			Value string `json:"url"`
		} `json:"url"`
		Status *int `json:"status"`
	}
	if json.Unmarshal(r.cli("connector", "list"), &links) != nil || len(links) != 1 || links[0].URL.Value != "tcp://"+a.Relay ||
		links[0].Status == nil || *links[0].Status != 0 {
		return "disconnected"
	}
	var peers []struct {
		IP   string `json:"ipv4"`
		Host string `json:"hostname"`
		Cost string `json:"cost"`
	}
	if json.Unmarshal(r.cli("peer"), &peers) != nil {
		return "disconnected"
	}
	local, relay := 0, 0
	for _, p := range peers {
		if p.Cost == "Local" {
			if p.IP != a.Address || p.Host != a.ID {
				return "fault"
			}
			local++
		}
		if p.Cost == "p2p" {
			if p.Host != "PublicServer_CP-D" || p.IP != "" {
				return "disconnected"
			}
			relay++
		}
	}
	if local != 1 || relay != 1 {
		return "disconnected"
	}
	info := r.verify("observe", r.cli("credential", "list"))
	if !r.alive() || info.Stage != "runtime_metadata_match" || info.Digest != r.digest || info.Version != d.Generation ||
		info.Active == 0 || info.Contact != d.ID || time.Now().Unix() >= r.stopAt {
		return "fault"
	}
	return "running"
}
