package main

import (
	"bytes"
	"context"
	"crypto/ecdh"
	"crypto/rand"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/netip"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"runtime"
	"strconv"
	"strings"
	"time"
)

var baseEnv = []string{"PATH=/usr/sbin:/usr/bin:/sbin:/bin", "LANG=C", "RUST_LOG=error", "TOKIO_WORKER_THREADS=2"}
var identifier = regexp.MustCompile("^[a-zA-Z0-9][a-zA-Z0-9._-]{0,63}$")

func (a app) call(dir, action string, args ...string) ([]byte, error) {
	return a.callContext(context.Background(), dir, action, args...)
}

func (a app) callContext(parent context.Context, dir, action string, args ...string) ([]byte, error) {
	timeout := 12 * time.Second
	if action == "approve" || action == "pair-admit" || action == "recover" || action == "auto-renew" {
		timeout = 75 * time.Second
	}
	if action == "verify" {
		timeout = 22 * time.Second
	}
	ctx, cancel := context.WithTimeout(parent, timeout)
	defer cancel()
	c := exec.CommandContext(ctx, a.exe("clusterpilot-network"), append([]string{action, dir}, args...)...)
	if action == "auto-renew" && runtime.GOOS == "linux" {
		// The timer runs on a different goroutine from the service loop.
		// Keep its creating thread alive until the voter has been reaped.
		// A crashed supervisor must not leave a proposer without its lock.
		runtime.LockOSThread()
		defer runtime.UnlockOSThread()
		bindChildLifetime(c)
	}
	c.Env = baseEnv
	var msg bytes.Buffer
	c.Stderr = &msg
	out, err := c.Output()
	if ctx.Err() != nil {
		return nil, errors.New("timed out, inspect status before retrying")
	}
	if err != nil {
		if strings.HasPrefix(msg.String(), "network operation") && msg.Len() < 200 {
			return nil, fmt.Errorf("%s: %s", action, strings.TrimSpace(msg.String()))
		}
		return nil, fmt.Errorf("network command failed: %s", action)
	}
	if !json.Valid(out) || len(out) > 4<<20 {
		return nil, errors.New("invalid network engine response")
	}
	return out, nil
}

func (a app) engine(dir, action string, args ...string) (report, error) {
	return a.engineContext(context.Background(), dir, action, args...)
}

func (a app) engineContext(ctx context.Context, dir, action string, args ...string) (report, error) {
	b, err := a.callContext(ctx, dir, action, args...)
	if err != nil {
		return nil, err
	}
	var result report
	err = decode(b, &result)
	return result, err
}

func (a app) selfTest() error {
	if r, err := a.engine(a.root, "node-api"); err != nil || r["schema"] != float64(1) {
		return errors.New("network engine self-check failed")
	}
	for _, bin := range []string{"cpilot", "easytier-core", "easytier-cli"} {
		ctx, cancel := context.WithTimeout(context.Background(), 8*time.Second)
		c := exec.CommandContext(ctx, a.exe(bin), "--version")
		c.Env = baseEnv
		b, err := c.Output()
		cancel()
		ok := strings.Contains(string(b), "2.6.4-8428a89d")
		if bin == "cpilot" {
			ok = strings.TrimSpace(string(b)) == "ClusterPilot Node API 1"
		}
		if err != nil || !ok {
			return fmt.Errorf("%s incompatible with this package", bin)
		}
	}
	return nil
}

func random(n int) ([]byte, error) {
	b := make([]byte, n)
	_, err := rand.Read(b)
	return b, err
}

type config struct {
	Network, Name, Site, IP, Root string
	Generation                    uint64
	RPC, Sync, Forward            int
	Native                        bool
	Loopback                      bool
	Instance                      string
}

func (c config) validate() error {
	addr, err := netip.ParseAddr(c.IP)
	if err != nil || !addr.Is4() || !addr.IsPrivate() || addr.As4()[3] == 0 || addr.As4()[3] == 255 {
		return errors.New("expected a private /24 host IP")
	}
	if !identifier.MatchString(c.Network) || !identifier.MatchString(c.Name) || !identifier.MatchString(c.Site) || c.Generation == 0 {
		return errors.New("invalid network, device ID, site or generation")
	}
	for _, name := range []string{c.Network, c.Name, c.Site} {
		switch strings.ToLower(name) {
		case "direct", "unknown", "absent":
			return errors.New("name reserved for path reporting")
		}
	}
	if c.Native && (runtime.GOOS != "linux" || c.Loopback) {
		return errors.New("native interface requires Linux")
	}
	if c.Sync < 1024 || c.Sync > 65535 || c.RPC < 1024 || c.RPC > 65535 || c.Sync == c.RPC || c.Forward < 1024 || c.Forward > 65280 ||
		(c.Sync >= c.Forward && c.Sync <= c.Forward+255) || (c.RPC >= c.Forward && c.RPC <= c.Forward+255) {
		return errors.New("overlapping or invalid ports")
	}
	return nil
}

func (a app) config() (config, error) {
	var cfg config
	if err := load(a.path("device", "config.json"), &cfg); err != nil {
		return cfg, errors.New("create a network or request to join first")
	}
	if err := cfg.validate(); err != nil {
		return cfg, err
	}
	dir := a.netdir()
	if cfg.Native {
		if exists(filepath.Join(dir, "forward-base.json")) {
			return cfg, errors.New("unexpected forwarding profile")
		}
	} else {
		var base int
		if load(filepath.Join(dir, "forward-base.json"), &base) != nil || base != cfg.Forward {
			return cfg, errors.New("missing forwarding profile")
		}
	}
	return cfg, nil
}

// create NET ID SITE IP CONTACT OWNER [BASE] [tun]
// join NET@ROOT ID SITE IP [BASE] [tun] [GENERATION]
func parseDevice(args []string, first bool) (config, error) {
	c := config{Network: args[0], Name: args[1], Site: args[2], IP: args[3], Generation: 1, Sync: 17412, RPC: 17413, Forward: 17500}
	rest := args[4:]
	if first {
		rest = rest[2:]
	} else {
		var ok bool
		c.Network, c.Root, ok = strings.Cut(args[0], "@")
		k, e := base64.StdEncoding.Strict().DecodeString(c.Root)
		if !ok || e != nil || len(k) != 32 {
			return c, errors.New("expected NETWORK@OWNER_PUBLIC from the owner")
		}
	}
	for _, opt := range rest {
		switch {
		case opt == "tun":
			c.Native = true
		case opt == "loopback":
			c.Loopback = true
		case strings.HasPrefix(opt, "port="):
			n, e := strconv.ParseUint(opt[5:], 10, 16)
			if e != nil {
				return c, errors.New("expected port=NUMBER")
			}
			c.Sync = int(n)
			c.RPC = c.Sync + 1
			c.Forward = c.Sync + 2
		case !first && strings.HasPrefix(opt, "generation="):
			c.Generation, _ = strconv.ParseUint(strings.TrimPrefix(opt, "generation="), 10, 52)
		default:
			return c, errors.New("unknown installation option")
		}
	}
	return c, c.validate()
}

func (a app) applySpec(dir string, c config, first bool) (report, error) {
	key, err := ecdh.X25519().GenerateKey(rand.Reader)
	if err != nil {
		return nil, err
	}
	if err = write(filepath.Join(dir, "mesh.key"), []byte(base64.StdEncoding.EncodeToString(key.Bytes())), 0600); err != nil {
		return nil, err
	}
	if first {
		secret, err := random(32)
		if err != nil {
			return nil, err
		}
		if err = write(filepath.Join(dir, "publisher.key"), []byte(base64.StdEncoding.EncodeToString(secret)), 0600); err != nil {
			return nil, err
		}
	}
	netdir := filepath.Join(dir, "network")
	if _, err = a.engine(netdir, "enroll", c.Network, c.Name, c.Root); err != nil {
		return nil, err
	}
	if !c.Native {
		if err = save(filepath.Join(netdir, "forward-base.json"), c.Forward); err != nil {
			return nil, err
		}
	}
	now := time.Now().Unix()
	spec := report{"incarnation": c.Generation, "domain": c.Site, "ipv4": c.IP, "sync": c.signedEndpoint(),
		"credential": report{"id": fmt.Sprintf("node-%s-%d", c.Name, c.Generation), "pubkey": key.PublicKey().Bytes(),
			"created_at_unix": now, "expiry_unix": now + 365*86400}}
	path := filepath.Join(dir, "request-spec.json")
	if err = save(path, spec); err != nil {
		return nil, err
	}
	if first {
		return a.engine(netdir, "request", path)
	}
	return a.issueRequest(dir)
}

func (a app) issueRequest(dir string) (report, error) {
	r, err := a.engine(filepath.Join(dir, "network"), "pair-request", filepath.Join(dir, "request-spec.json"))
	if err != nil {
		return nil, err
	}
	if err = save(filepath.Join(dir, "application.json"), r["envelope"]); err != nil {
		return nil, err
	}
	return report{"state": "pending_approval", "request": a.path("device", "application.json"), "fingerprint": r["fingerprint"], "window_seconds": 600}, nil
}

func (a app) initialize(args []string, first bool) (report, error) {
	cfg, err := parseDevice(args, first)
	if err != nil {
		return nil, err
	}
	device := a.path("device")
	if exists(device) {
		return nil, errors.New("identity already exists, use status, reissue or an approved replacement")
	}
	stage, err := os.MkdirTemp(a.root, ".joining-")
	if err != nil {
		return nil, err
	}
	defer os.RemoveAll(stage)
	instance, err := random(16)
	if err != nil {
		return nil, err
	}
	instance[6] = (instance[6] & 0xf) | 0x40
	instance[8] = (instance[8] & 0x3f) | 0x80
	cfg.Instance = fmt.Sprintf("%x-%x-%x-%x-%x", instance[:4], instance[4:6], instance[6:8], instance[8:10], instance[10:])
	var owner string
	if first {
		owner = args[5]
		if !cfg.validListener(args[4]) || !filepath.IsAbs(owner) || exists(owner) ||
			strings.HasPrefix(filepath.Clean(owner)+"/", a.root+"/") {
			return nil, errors.New("supply a reachable IPv4:port and a new absolute owner directory outside the installation")
		}
		if err = free(args[4]); err != nil {
			return nil, err
		}
		parent, e := filepath.EvalSymlinks(filepath.Dir(owner))
		if e != nil || strings.HasPrefix(filepath.Join(parent, filepath.Base(owner))+"/", a.root+"/") {
			return nil, errors.New("owner directory needs an existing parent outside the installation")
		}
		trust, e := a.engine(owner, "owner", cfg.Network)
		if e != nil {
			return nil, e
		}
		cfg.Root = trust["root"].(string)
	}
	r, err := a.applySpec(stage, cfg, first)
	if err != nil {
		return nil, err
	}
	if first {
		now := time.Now().Unix()
		plan := report{"network": cfg.Network, "version": 1, "previous": "", "issued_unix": now, "expires_unix": now + 7*86400,
			"managers": []string{cfg.Name}, "publishers": []string{cfg.Name}, "devices": []report{r},
			"contacts": []report{{"id": cfg.Name, "domain": cfg.Site, "relay_only": false, "endpoint": args[4]}}}
		planFile := filepath.Join(stage, "genesis.json")
		if err = save(planFile, plan); err != nil {
			return nil, err
		}
		review, e := a.engine(owner, "review", planFile)
		if e != nil {
			return nil, e
		}
		digest := review["digest"].(string)
		if _, err = a.engine(owner, "bootstrap", planFile, digest); err != nil {
			return nil, err
		}
		history, e := a.call(owner, "export")
		if e != nil {
			return nil, e
		}
		path := filepath.Join(stage, "initial.json")
		if err = write(path, history, 0600); err != nil {
			return nil, err
		}
		if _, err = a.engine(filepath.Join(stage, "network"), "install", path, digest); err != nil {
			return nil, err
		}
		r = report{"state": "created", "network_pin": cfg.Network + "@" + cfg.Root, "head": digest, "device": cfg.Name}
	}
	if err = save(filepath.Join(stage, "config.json"), cfg); err != nil {
		return nil, err
	}
	if err = os.Rename(stage, device); err != nil {
		return nil, err
	}
	if err = syncDir(a.root); err != nil {
		return nil, err
	}
	return r, nil
}

func (c config) validListener(input string) bool {
	endpoint, e := netip.ParseAddrPort(input)
	ip := endpoint.Addr()
	return e == nil && ip.Is4() && !ip.IsUnspecified() && !ip.IsMulticast() && !ip.IsLinkLocalUnicast() &&
		ip.IsLoopback() == c.Loopback && ip.String() != c.IP && endpoint.Port() >= 1024 && ip.As4() != [4]byte{255, 255, 255, 255}
}

// A signed contact is a discovery hint, not OS permission to bind a port.
// Local approval also lets ordinary peers advertise an optional direct path.
func (a app) listener(input string) (report, error) {
	if running, err := a.running(); err != nil || running {
		return nil, errors.New("stop the local service before changing its listener")
	}
	c, err := a.config()
	if err != nil {
		return nil, err
	}
	if input == "off" {
		input = ""
	} else if !c.validListener(input) {
		return nil, errors.New("expected a local underlay IPv4 address and non-privileged TCP port")
	} else if err = free(input); err != nil {
		return nil, err
	}
	if err = save(a.path("device", "listener.json"), input); err != nil {
		return nil, err
	}
	return report{"state": "configured", "listening": false, "enabled_on_start": input != ""}, nil
}

func (a app) export(path string) (report, error) {
	status, err := a.engine(a.netdir(), "status")
	if err != nil {
		return nil, err
	}
	b, err := a.call(a.netdir(), "export")
	if err != nil {
		return nil, err
	}
	after, err := a.engine(a.netdir(), "status")
	if err != nil {
		return nil, err
	}
	digest := status["head"].(report)["digest"]
	if digest != after["head"].(report)["digest"] || after["enrolled"] != true {
		return nil, errors.New("state changed, retry export")
	}
	if err = publish(path, b); err != nil {
		return nil, err
	}
	return report{"head": digest, "history": path}, nil
}

func (a app) admit(args []string) (report, error) {
	if exists(args[2]) {
		return nil, errors.New("choose a new history file or check status")
	}
	r, err := a.engine(a.netdir(), "pair-admit", args[0], args[1])
	if err != nil {
		return nil, err
	}
	if r["outcome"] == "recovered_previous" {
		return nil, errors.New("another decision recovered, check status and repeat approval")
	}
	out, err := a.export(args[2])
	if err != nil {
		return nil, fmt.Errorf("decision stored, use export: %w", err)
	}
	out["outcome"] = r["outcome"]
	out["fingerprint"] = args[1]
	return out, nil
}

func (a app) change(action string, args []string) (report, error) {
	dir := a.netdir()
	var owner string
	if action == "managers" || action == "publishers" {
		owner = args[0]
		args = args[1:]
	}
	if action == "renew" {
		args = []string{strconv.FormatInt(time.Now().Unix()+7*86400-1, 10)}
	}
	if action == "move" {
		cfg, e := a.config()
		if e != nil {
			return nil, e
		}
		s, e := a.snapshot(cfg)
		if e != nil {
			return nil, e
		}
		var endpoint string
		for _, peer := range s.Plan.Devices {
			if peer.ID != args[0] {
				continue
			}
			original, e := netip.ParseAddrPort(peer.Sync)
			if e != nil {
				return nil, e
			}
			address := cfg
			address.IP = args[1]
			address.Sync = int(original.Port())
			if !sameSubnet(cfg.IP, args[1]) {
				return nil, errors.New("choose a host address within the current private /24")
			}
			endpoint = address.signedEndpoint()
		}
		if endpoint == "" {
			return nil, errors.New("unknown peer")
		}
		args = append(args, endpoint)
	}
	raw, err := a.call(dir, "draft", append([]string{action}, args...)...)
	if err != nil {
		return nil, err
	}
	if action == "contacts" {
		var plan struct{ Contacts []struct{ Endpoint string } }
		if json.Unmarshal(raw, &plan) != nil || len(plan.Contacts) == 0 {
			return nil, errors.New("at least one contact is required")
		}
		for _, v := range plan.Contacts {
			endpoint, e := netip.ParseAddrPort(v.Endpoint)
			if e != nil || endpoint.Port() < 1024 {
				return nil, errors.New("unsupported contact endpoint")
			}
		}
	}
	work, err := os.MkdirTemp(a.root, ".change-")
	if err != nil {
		return nil, err
	}
	defer os.RemoveAll(work)
	file := filepath.Join(work, "plan.json")
	if err = write(file, raw, 0600); err != nil {
		return nil, err
	}
	review, err := a.engine(dir, "review", file)
	if err != nil {
		return nil, err
	}
	digest := review["digest"].(string)
	approve := []string{file, digest}
	if review["owner_required"] == true {
		if owner == "" {
			return nil, errors.New("owner designation required")
		}
		history := filepath.Join(work, "history.json")
		h, e := a.export(history)
		if e != nil {
			return nil, e
		}
		if _, err = a.call(owner, "install", history, h["head"].(string)); err != nil {
			return nil, err
		}
		b, e := a.call(owner, "designate", file, digest)
		if e != nil {
			return nil, e
		}
		signature := filepath.Join(work, "designation.json")
		if err = write(signature, b, 0600); err != nil {
			return nil, err
		}
		approve = append(approve, signature)
	}
	return a.engine(dir, "approve", approve...)
}

func sameSubnet(from, to string) bool {
	old, e1 := netip.ParseAddr(from)
	ip, e2 := netip.ParseAddr(to)
	return e1 == nil && e2 == nil && ip.Is4() && ip.IsPrivate() && netip.PrefixFrom(old, 24).Contains(ip) &&
		ip.As4()[3] != 0 && ip.As4()[3] != 255
}

// Only apply the address for this identity in an already installed decision.
// Never accept an arbitrary local override of the endpoint or member ID.
func (a app) adoptAddress(head string) (report, error) {
	if running, err := a.running(); err != nil || running {
		return nil, errors.New("stop the local node before adopting a signed address")
	}
	cfg, err := a.config()
	if err != nil {
		return nil, err
	}
	raw, err := a.call(a.netdir(), "snapshot")
	if err != nil {
		return nil, err
	}
	var s snapshot
	if json.Unmarshal(raw, &s) != nil || s.Status.Head.Digest != head || !sameSubnet(cfg.IP, s.self().IPv4) {
		return nil, errors.New("unexpected membership digest or address")
	}
	cfg.IP = s.self().IPv4
	if current, e := a.snapshot(cfg); e != nil || current.Status.Head.Digest != head {
		return nil, errors.New("cannot apply this assignment to the local identity")
	}
	if err = save(a.path("device", "config.json"), cfg); err != nil {
		return nil, err
	}
	return report{"state": "approved_stopped", "address": cfg.IP, "version": s.Status.Head.Version}, nil
}

// Only a physically provisioned, explicitly designated publisher may import
// the existing network secret. There is deliberately no export, RPC or Pi
// equivalent. Operators use a separate protected file descriptor, never argv.
func (a app) provision(head string, input io.Reader) (report, error) {
	cfg, err := a.config()
	if err != nil {
		return nil, err
	}
	s, err := a.snapshot(cfg)
	if err != nil || !s.publisher() || s.Status.Head.Digest != head {
		return nil, errors.New("expected current owner-designated publisher and verified head")
	}
	data, err := io.ReadAll(io.LimitReader(input, 45))
	secret, invalid := base64.StdEncoding.Strict().DecodeString(string(data))
	if err != nil || invalid != nil || len(secret) != 32 || len(data) != 44 || bytes.Equal(secret, make([]byte, 32)) {
		return nil, errors.New("invalid publisher provisioning input")
	}
	s, err = a.snapshot(cfg)
	if err != nil || !s.publisher() || s.Status.Head.Digest != head {
		return nil, errors.New("publisher assignment changed")
	}
	if err = publish(a.path("device", "publisher.key"), data); err != nil {
		return nil, err
	}
	return report{"state": "provisioned", "device": cfg.Name, "version": s.Status.Head.Version, "runtime_verified": false}, nil
}
