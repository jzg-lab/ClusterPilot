package main

import (
	"bytes"
	"crypto/ecdh"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"net"
	"net/netip"
	"os"
	"os/exec"
	"path/filepath"
	"strconv"
	"time"
)

type credential struct {
	Pubkey []byte
	Until  int64 `json:"expiry_unix"`
}
type device struct {
	ID, IPv4, Sync string
	Incarnation    uint64
	Credential     *credential
}
type head struct {
	Version uint64
	Digest  string
}
type source struct {
	IPv4    string
	Expires int64 `json:"expires_unix"`
}
type snapshot struct {
	Plan struct {
		Contacts   []struct{ ID, Endpoint string }
		Network    string
		Devices    []device
		Managers   []string
		Publishers []string
		Expires    int64 `json:"expires_unix"`
	}
	Status struct {
		Head     head
		Device   string
		Enrolled bool
		Live     bool `json:"publication_valid"`
	}
	Ingress struct {
		IPv4    string
		Sources []source
	}
}

func (s snapshot) manager() bool {
	for _, id := range s.Plan.Managers {
		if id == s.Status.Device {
			return true
		}
	}
	return false
}

func (s snapshot) publisher() bool {
	for _, id := range s.Plan.Publishers {
		if id == s.Status.Device {
			return true
		}
	}
	return false
}
func (s snapshot) self() device {
	for _, d := range s.Plan.Devices {
		if d.ID == s.Status.Device {
			return d
		}
	}
	return device{}
}

func (a app) snapshot(cfg config) (snapshot, error) {
	var s snapshot
	b, err := a.call(a.netdir(), "snapshot")
	if err != nil {
		return s, err
	}
	if json.Unmarshal(b, &s) != nil || cfg.Name != s.Status.Device || cfg.Network != s.Plan.Network || !s.Status.Live || !s.Status.Enrolled || s.self().Incarnation != cfg.Generation ||
		s.self().IPv4 != cfg.IP || s.Ingress.IPv4 != cfg.IP || s.self().Sync != cfg.signedEndpoint() || s.self().Credential == nil ||
		s.self().Credential.Until <= time.Now().Unix() {
		return s, errors.New("network expired, retired or inconsistent with this installation")
	}
	return s, nil
}

func local(port int) string { return "127.0.0.1:" + strconv.Itoa(port) }
func (c config) signedEndpoint() string {
	if c.Loopback {
		return local(c.Sync)
	}
	return fmt.Sprintf("%s:%d", c.IP, c.Sync)
}
func (c config) endpoint() string {
	if c.Native {
		return fmt.Sprintf("%s:%d", c.IP, c.Sync)
	}
	return local(c.Sync)
}

type profile struct {
	Publisher bool
	Grants    string
	Listen    string
	Peers     []string
	Forwards  []string
}

func (a app) profile(c config, s snapshot) (profile, error) {
	var p profile
	approved := a.path("device", "listener.json")
	if exists(approved) {
		if load(approved, &p.Listen) != nil || (p.Listen != "" && !c.validListener(p.Listen)) {
			return p, errors.New("invalid locally approved listener")
		}
	} else if path := a.path("device", "genesis.json"); exists(path) {
		// Creation consents to listening as the initial contact only.
		// Losing the role closes that listener without enabling another.
		var initial struct {
			Contacts []struct{ ID, Endpoint string }
		}
		b, err := readFile(path, 1<<20)
		if err != nil || json.Unmarshal(b, &initial) != nil || len(initial.Contacts) != 1 || initial.Contacts[0].ID != c.Name ||
			!c.validListener(initial.Contacts[0].Endpoint) {
			return p, errors.New("set a local listener for the initial contact")
		}
		for _, contact := range s.Plan.Contacts {
			if contact.ID == c.Name && contact.Endpoint == initial.Contacts[0].Endpoint {
				p.Listen = contact.Endpoint
			}
		}
	}
	p.Publisher = s.publisher()
	if p.Publisher {
		if _, err := a.engine(a.netdir(), "check"); err != nil {
			if _, err = a.engine(a.netdir(), "render"); err != nil {
				return p, err
			}
		}
		b, err := readFile(a.path("device", "network", "members.json"), 4<<20)
		if err != nil {
			return p, err
		}
		p.Grants = sha(b)
	}
	for _, contact := range s.Plan.Contacts {
		endpoint, err := netip.ParseAddrPort(contact.Endpoint)
		if err != nil || endpoint.Addr().IsLoopback() != c.Loopback || endpoint.Addr().IsLinkLocalUnicast() || endpoint.Port() < 1024 {
			return p, errors.New("unsupported contact address")
		}
		if contact.ID != c.Name {
			p.Peers = append(p.Peers, "tcp://"+contact.Endpoint)
		}
	}
	if p.Listen == "" && len(p.Peers) == 0 {
		return p, errors.New("no approved contacts")
	}
	if !c.Native {
		for _, d := range s.Plan.Devices {
			if d.ID == c.Name {
				continue
			}
			addr, err := netip.ParseAddr(d.IPv4)
			if err != nil || !addr.Is4() {
				return p, errors.New("invalid forwarding address")
			}
			port := c.Forward + int(addr.As4()[3])
			dest, err := netip.ParseAddrPort(d.Sync)
			if err != nil {
				return p, errors.New("invalid sync endpoint")
			}
			p.Forwards = append(p.Forwards, "tcp://"+local(port)+"/"+netip.AddrPortFrom(addr, dest.Port()).String())
		}
	}
	return p, nil
}

func (p profile) digest() string {
	b, _ := json.Marshal(p)
	return sha(b)
}

func (p profile) transportDigest() string {
	p.Forwards = nil
	return p.digest()
}

func (a app) meshCommand(c config, s snapshot, p profile, run string) (*exec.Cmd, error) {
	key, err := readFile(a.path("device", "mesh.key"), 64)
	if err != nil {
		return nil, errors.New("local mesh key unavailable")
	}
	raw, err := base64.StdEncoding.Strict().DecodeString(string(key))
	if err != nil {
		return nil, errors.New("invalid local key")
	}
	sk, err := ecdh.X25519().NewPrivateKey(raw)
	if err != nil || !bytes.Equal(sk.PublicKey().Bytes(), s.self().Credential.Pubkey) {
		return nil, errors.New("mesh identity differs from approved identity")
	}
	cfg := filepath.Join(run, "node.toml")
	if err = write(cfg, []byte(fmt.Sprintf("instance_id = %q\n", c.Instance)), 0600); err != nil {
		return nil, err
	}
	args := []string{"-c", cfg, "--network-name", c.Network, "--hostname", c.Name,
		"--instance-name", "cp-" + c.Name, "--secure-mode", "true", "--private-mode", "true",
		"--disable-upnp", "--disable-ipv6", "--disable-udp-hole-punching", "--disable-tcp-hole-punching",
		"--stun-servers", "--stun-servers-v6", "--accept-dns", "false", "--rpc-portal", local(c.RPC),
		"--rpc-portal-whitelist", "127.0.0.1", "--ipv4", c.IP + "/24"}
	if c.Native {
		args = append(args, "--dev-name", c.iface())
	} else {
		args = append(args, "--no-tun", "--tcp-whitelist", strconv.Itoa(c.Sync), "--udp-whitelist", "0")
		if len(p.Forwards) > 0 {
			args = append(append(args, "--port-forward"), p.Forwards...)
		}
	}
	if p.Listen == "" {
		args = append(args, "--no-listener")
	} else {
		args = append(args, "--listeners", "tcp://"+p.Listen, "--mapped-listeners", "tcp://"+p.Listen)
	}
	if len(p.Peers) > 0 {
		args = append(append(args, "--peers"), p.Peers...)
	}
	env := append([]string{}, baseEnv...)
	if p.Publisher {
		secret, err := readFile(a.path("device", "publisher.key"), 128)
		if err != nil || len(secret) != 44 {
			return nil, errors.New("publisher requires separate local provisioning")
		}
		b, err := readFile(a.path("device", "network", "members.json"), 4<<20)
		if err != nil || sha(b) != p.Grants {
			return nil, errors.New("membership changed while preparing publication")
		}
		file := filepath.Join(run, "live-members.json")
		if err = write(file, b, 0600); err != nil {
			return nil, err
		}
		args = append(args, "--credential-file", file)
		env = append(env, "ET_NETWORK_SECRET="+string(secret), "ET_LOCAL_PRIVATE_KEY="+string(key))
	} else {
		env = append(env, "ET_CREDENTIAL="+string(key))
	}
	cmd := exec.Command(a.exe("easytier-core"), args...)
	cmd.Dir = run
	cmd.Env = env
	return cmd, nil
}

type process struct {
	cmd  *exec.Cmd
	done chan struct{}
}

func launch(cmd *exec.Cmd) (*process, error) {
	bindChildLifetime(cmd)
	if err := cmd.Start(); err != nil {
		return nil, err
	}
	p := &process{cmd: cmd, done: make(chan struct{})}
	go func() { _ = cmd.Wait(); close(p.done) }()
	return p, nil
}
func (p *process) alive() bool {
	if p == nil {
		return false
	}
	select {
	case <-p.done:
		return false
	default:
		return true
	}
}
func (p *process) stop() {
	if !p.alive() {
		return
	}
	_ = p.cmd.Process.Signal(os.Interrupt)
	select {
	case <-p.done:
	case <-time.After(1500 * time.Millisecond):
		_ = p.cmd.Process.Kill()
		<-p.done
	}
}

// One service session owns the process handles, a private working directory
// and (in optional Linux native mode only) its own overlay filter.
type session struct {
	mesh, engine           *process
	run, profile           string
	transport, appliedHead string
	filter                 guard
}

// Only a change to the local no-TUN forwarding set can be applied live.
// Rust derives both sets from signed history and checks EasyTier readback.
// On any discrepancy the normal restart path tears down partial changes.
func (a app) refreshForwards(t *session, c config, s snapshot, p profile) bool {
	if c.Native || c.Instance == "" || p.Publisher || t.appliedHead == "" ||
		t.transport != p.transportDigest() || !t.mesh.alive() || !t.engine.alive() {
		return false
	}
	r, err := a.engine(a.netdir(), "refresh-forwards", c.Instance, t.appliedHead, s.Status.Head.Digest)
	ok := err == nil && currentStatusHead(r) == s.Status.Head.Digest && t.mesh.alive() && t.engine.alive()
	fields := report{"version": s.Status.Head.Version, "confirmed": ok}
	if ok {
		fields["added"], fields["removed"] = r["added"], r["removed"]
		t.profile = p.digest()
		t.appliedHead = s.Status.Head.Digest
	}
	_ = a.audit("refresh_forwards", fields)
	return ok
}

func (t *session) stop() {
	t.engine.stop()
	t.mesh.stop()
	if t.run != "" {
		_ = os.RemoveAll(t.run)
	}
	t.run = ""
}

func ready(addr string) bool {
	c, err := net.DialTimeout("tcp4", addr, 200*time.Millisecond)
	if err != nil {
		return false
	}
	c.Close()
	return true
}
func free(endpoint string) error {
	sock, err := net.Listen("tcp4", endpoint)
	if err != nil {
		return errors.New("local port is already in use or unavailable")
	}
	return sock.Close()
}

func (a app) spawn(t *session, c config, s snapshot, p profile) error {
	t.stop()
	if err := free(local(c.RPC)); err != nil {
		return err
	}
	if !c.Native {
		if err := free(c.endpoint()); err != nil {
			return err
		}
		for _, d := range s.Plan.Devices {
			if d.ID == c.Name {
				continue
			}
			addr, e := netip.ParseAddr(d.IPv4)
			if e != nil || !addr.Is4() || free(local(c.Forward+int(addr.As4()[3]))) != nil {
				return errors.New("local forwarding port in use")
			}
		}
	}
	if p.Listen != "" {
		if err := free(p.Listen); err != nil {
			return err
		}
	}
	run, err := os.MkdirTemp(a.path("device"), ".running-")
	if err != nil {
		return err
	}
	t.run = run
	cmd, err := a.meshCommand(c, s, p, run)
	if err != nil {
		return err
	}
	t.mesh, err = launch(cmd)
	if err != nil {
		return err
	}
	deadline := time.Now().Add(10 * time.Second)
	for {
		if !t.mesh.alive() {
			return errors.New("mesh process exited during startup")
		}
		if _, err = a.engine(a.netdir(), "observer", a.exe("easytier-cli"), strconv.Itoa(c.RPC)); err == nil {
			if free(c.endpoint()) == nil {
				break
			}
		}
		if time.Now().After(deadline) {
			return errors.New("mesh or private listener not ready")
		}
		time.Sleep(120 * time.Millisecond)
	}
	listener := exec.Command(a.exe("clusterpilot-network"), "serve", a.netdir(), c.endpoint())
	listener.Dir = run
	listener.Env = baseEnv
	t.engine, err = launch(listener)
	if err != nil {
		return err
	}
	for !ready(c.endpoint()) {
		if !t.engine.alive() || time.Now().After(deadline) {
			return errors.New("signed endpoint failed to start")
		}
		time.Sleep(70 * time.Millisecond)
	}
	if p.Publisher {
		if _, err = a.engine(a.netdir(), "check-publisher"); err != nil {
			return err
		}
	}
	t.profile = p.digest()
	t.transport = p.transportDigest()
	t.appliedHead = s.Status.Head.Digest
	return nil
}
