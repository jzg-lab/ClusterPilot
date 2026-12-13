package main

import (
	"bytes"
	"context"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"net"
	"os"
	"os/exec"
	"path/filepath"
	"strconv"
	"strings"
	"time"
)

type bootstrapTarget struct {
	PublicIP       string `json:"public_ip"`
	PrivateName    string `json:"private_name"`
	PrivateIP      string `json:"private_ip"`
	Port           int    `json:"port"`
	User           string `json:"user"`
	IdentityFile   string `json:"identity_file"`
	KnownHostsFile string `json:"known_hosts_file"`
	BundleFile     string `json:"bundle_file"`
	MembershipFile string `json:"membership_file"`
}

type membership struct {
	Node        string `json:"node"`
	Hostname    string `json:"hostname"`
	TrustDigest string `json:"trust_digest"`
	RequestID   string `json:"request_id"`
}

func (t bootstrapTarget) valid() bool {
	public, private := net.ParseIP(t.PublicIP), net.ParseIP(t.PrivateIP)
	if public == nil || !private.IsPrivate() || private.Equal(public) || !validHostname(t.PrivateName) || !validID(t.User) || t.Port < 1 || t.Port > 65535 {
		return false
	}
	for _, path := range []string{t.IdentityFile, t.KnownHostsFile, t.BundleFile, t.MembershipFile} {
		if !filepath.IsAbs(path) {
			return false
		}
	}
	return true
}

// Resolve the node name once and dial the checked address. A DNS fallback to
// the public SSH entrance must never count as private-network verification.
func (t bootstrapTarget) privateAddress(ctx context.Context) (string, error) {
	ips, err := net.DefaultResolver.LookupIP(ctx, "ip", t.PrivateName)
	if err != nil {
		return "", err
	}
	if len(ips) == 0 {
		return "", errors.New("missing private address")
	}
	expected := net.ParseIP(t.PrivateIP)
	for _, ip := range ips {
		if !ip.Equal(expected) {
			return "", errors.New("unexpected private address")
		}
	}
	return expected.String(), nil
}

func validHostname(name string) bool {
	if len(name) > 253 || name == "" {
		return false
	}
	for _, label := range strings.Split(name, ".") {
		if !validID(label) || len(label) > 63 || strings.Contains(label, "_") || strings.HasPrefix(label, "-") || strings.HasSuffix(label, "-") {
			return false
		}
	}
	return true
}

func readMember(path, node string) (membership, error) {
	var m membership
	if err := loadConfig(path, &m); err != nil {
		return m, err
	}
	if m.Node != node || !validHostname(m.Hostname) || !isHex(m.TrustDigest, 32) || !isHex(m.RequestID, 16) {
		return m, errors.New("invalid membership record")
	}
	return m, nil
}

func saveMember(path string, member membership) error {
	f, err := os.CreateTemp(filepath.Dir(path), ".enrolling-")
	if err != nil {
		return err
	}
	defer os.Remove(f.Name())
	defer f.Close()
	if err = f.Chmod(0640); err != nil {
		return err
	}
	if err = json.NewEncoder(f).Encode(member); err != nil {
		return err
	}
	if err = f.Sync(); err != nil {
		return err
	}
	if err = f.Close(); err != nil {
		return err
	}
	return os.Link(f.Name(), path)
}

// The target's restricted SSH key accepts only hostname and the approved bundle.
func (t bootstrapTarget) ssh(ctx context.Context, host, action string, input *os.File) (string, string) {
	args := []string{"-F", "/dev/null", "-T", "-o", "BatchMode=yes", "-o", "StrictHostKeyChecking=yes", "-o", "UserKnownHostsFile=" + t.KnownHostsFile,
		"-o", "GlobalKnownHostsFile=/dev/null", "-o", "HostKeyAlias=clusterpilot-target", "-o", "HostKeyAlgorithms=ssh-ed25519", "-o", "UpdateHostKeys=no",
		"-o", "IdentitiesOnly=yes", "-o", "IdentityAgent=none", "-o", "ClearAllForwardings=yes", "-o", "ConnectTimeout=5",
		"-i", t.IdentityFile, "-p", strconv.Itoa(t.Port), "-l", t.User, "--", host, action}
	cmd := exec.CommandContext(ctx, "/usr/bin/ssh", args...)
	cmd.Env = []string{"LC_ALL=C", "PATH=/usr/bin:/bin"}
	if input != nil {
		cmd.Stdin = input
	}
	var stderr bytes.Buffer
	cmd.Stderr = &stderr
	out, err := cmd.Output()
	if err != nil {
		if strings.Contains(stderr.String(), "Host key verification failed") {
			return "", "host_identity_error"
		}
		return "", "ssh_failed"
	}
	return strings.TrimSpace(string(out)), ""
}

func (t bootstrapTarget) enroll(ctx context.Context, e *event) (string, int) {
	keys, err := os.ReadFile(t.KnownHostsFile)
	if err != nil {
		return "target_unavailable", 503
	}
	sum := sha256.Sum256(keys)
	digest := hex.EncodeToString(sum[:])
	existing, err := readMember(t.MembershipFile, e.Node)
	if err == nil {
		if existing.TrustDigest != digest {
			return "host_identity_error", 409
		}
		e.Hostname = existing.Hostname
		return "already_joined", 200
	}
	if !errors.Is(err, os.ErrNotExist) {
		return "membership_unavailable", 503
	}
	host, reason := t.ssh(ctx, t.PublicIP, "hostname", nil)
	if reason != "" {
		return reason, 502
	}
	if !validHostname(host) {
		return "invalid_hostname", 502
	}
	file, err := os.Open(t.BundleFile)
	if err != nil {
		return "bundle_unavailable", 503
	}
	defer file.Close()
	if _, reason = t.ssh(ctx, t.PublicIP, "clusterpilot-install", file); reason != "" {
		return "install_failed", 502
	}
	verifyCtx, cancel := context.WithTimeout(ctx, 55*time.Second)
	defer cancel()
	for verifyCtx.Err() == nil {
		address, err := t.privateAddress(verifyCtx)
		if err != nil {
			return "private_address_error", 502
		}
		privateHost, failed := t.ssh(verifyCtx, address, "hostname", nil)
		if failed == "host_identity_error" || (failed == "" && privateHost != host) {
			return "private_identity_error", 502
		}
		if failed == "" {
			if err := saveMember(t.MembershipFile, membership{e.Node, host, digest, e.RequestID}); err != nil {
				return "membership_unavailable", 503
			}
			e.Hostname = host
			return "joined", 200
		}
		select {
		case <-verifyCtx.Done():
		case <-time.After(2 * time.Second):
		}
	}
	return "private_verify_failed", 502
}
