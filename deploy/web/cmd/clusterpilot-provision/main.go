// A-only handoff. Run through the authenticated management pipe with the
// exact registration code obtained on the intended device. No web handler.
package main

import (
	"bytes"
	"context"
	"encoding/base64"
	"encoding/json"
	"io"
	"net/netip"
	"os"
	"os/exec"
	"strings"
	"syscall"
	"time"

	"clusterpilot/web/internal/admission"
	"clusterpilot/web/mesh"
)

const (
	file    = "/var/lib/clusterpilot-web/publishers.json"
	monitor = "/var/lib/clusterpilot-admission-monitor/"
	control = "/etc/clusterpilot/easytier.env"
)

func private(path string) []byte {
	meta, e := os.Lstat(path)
	if e != nil || !meta.Mode().IsRegular() || meta.Mode().Perm()&0077 != 0 || meta.Size() > 4096 || meta.Sys().(*syscall.Stat_t).Uid != 0 {
		return nil
	}
	raw, e := os.ReadFile(path)
	if e != nil {
		return nil
	}
	return raw
}

func assignment(code string, now time.Time) []byte {
	_, _, id := mesh.PublisherKeys(code)
	if id == "" {
		return nil
	}
	entries := admission.LoadRegistry(file)
	if entries == nil {
		return nil
	}
	var configuration struct {
		Network string `json:"network"`
		IP      string `json:"ip"`
		Relay   string `json:"relay"`
		Port    int    `json:"port"`
	}
	if json.Unmarshal(private(monitor+"publisher.json"), &configuration) != nil || configuration.Port != 21776 {
		return nil
	}
	ip, e := netip.ParseAddr(configuration.IP)
	if e != nil || !ip.IsPrivate() || !ip.Is4() {
		return nil
	}
	var a admission.Assignment
	for i, device := range entries.Entries {
		if device.Code == code && device.ID == id && device.Mode == "enabled" {
			if device.Changed > now.UnixMilli()+1000 {
				return nil
			}
			v := ip.As4()
			// Stable non-reusable slot, including tombstones.
			v[3] = byte(224 + i)
			a.ID = id
			a.Network = configuration.Network
			a.Address = netip.AddrFrom4(v).String()
			a.Revision = device.Revision
			a.Issued = now.Unix()
			a.Relay = configuration.Relay + ":21776"
			if device.Host == "Mac" {
				a.Relay = "127.0.0.1:27462"
			}
		}
	}
	if a.ID == "" || a.Address == configuration.IP {
		return nil
	}

	// Reject an observed address conflict. The operator must also reserve
	// this /24 range for publishers in the installation's offline inventory.
	ctx, cancel := context.WithTimeout(context.Background(), 4*time.Second)
	defer cancel()
	cmd := exec.CommandContext(ctx, "/opt/clusterpilot/bin/easytier-cli", "-p", "127.0.0.1:15888", "-o", "json", "peer")
	cmd.Env = []string{"PATH=/usr/bin:/bin", "LANG=C"}
	out, e := cmd.Output()
	var peers []struct {
		IP   string `json:"ipv4"`
		Cost string `json:"cost"`
	}
	if e != nil || json.Unmarshal(out, &peers) != nil || len(peers) < 2 {
		return nil
	}
	local := false
	for _, peer := range peers {
		if peer.IP == a.Address {
			return nil
		}
		if peer.Cost == "Local" {
			local = true
		}
	}
	if !local {
		return nil
	}
	public, e := os.ReadFile(monitor + "signer/public.key")
	if e != nil {
		return nil
	}
	a.Pin, e = base64.StdEncoding.DecodeString(string(bytes.TrimSpace(public)))
	if e != nil {
		return nil
	}
	signed, ok := admission.Parse(private(monitor + "current.signed"))
	if !ok || !signed.Verify(a.Pin, now) || signed.Policy.Network != a.Network {
		return nil
	}
	if _, e = os.Lstat(monitor + "blocked"); !os.IsNotExist(e) {
		return nil
	}

	// Only A's original network authority is packaged. No member key,
	// issuer database, signing key, SSH material or business credentials.
	data := private(control)
	defer clear(data)
	seen := map[string]bool{}
	for _, line := range strings.Split(string(data), "\n") {
		if line == "" || strings.HasPrefix(line, "#") {
			continue
		}
		k, v, ok := strings.Cut(line, "=")
		if seen[k] || !ok {
			return nil
		}
		seen[k] = true
		switch k {
		case "ET_NETWORK_NAME":
			if v != a.Network {
				return nil
			}
		case "ET_NETWORK_SECRET":
			a.Authority = v
		default:
			return nil
		}
	}
	latest := admission.LoadRegistry(file)
	if len(seen) != 2 || latest == nil || latest.Revision != entries.Revision {
		return nil
	}
	for _, device := range latest.Entries {
		if device.ID == id && device.Code == code && device.Mode == "enabled" && device.Revision == a.Revision {
			return a.Seal(code)
		}
	}
	return nil
}

func main() {
	if len(os.Args) != 1 || os.Geteuid() != 0 {
		os.Exit(1)
	}
	if fi, e := os.Stdout.Stat(); e != nil || fi.Mode()&os.ModeCharDevice != 0 {
		os.Exit(1)
	}
	raw, e := io.ReadAll(io.LimitReader(os.Stdin, 129))
	if e != nil || len(raw) > 128 {
		os.Exit(1)
	}
	sealed := assignment(string(bytes.TrimSpace(raw)), time.Now())
	if len(sealed) == 0 {
		os.Exit(1)
	}
	if _, e = os.Stdout.Write(sealed); e != nil {
		os.Exit(1)
	}
}
