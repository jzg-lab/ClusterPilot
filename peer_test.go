//go:build peer

package main

import (
	"context"
	"crypto/ed25519"
	"crypto/rand"
	"crypto/x509"
	"encoding/hex"
	"encoding/json"
	"encoding/pem"
	"math/big"
	"net"
	"net/http"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

// Run with go test -tags peer -count=1 -v -run TestPeerContract .
func TestPeerContract(t *testing.T) {
	goBin := filepath.Join(t.TempDir(), "clusterpilot")
	for _, cmd := range []*exec.Cmd{
		exec.Command("go", "build", "-o", goBin, "."),
		exec.Command("cargo", "build", "--locked", "--manifest-path", "node-rs/Cargo.toml", "--target-dir", "node-rs/target"),
	} {
		if out, err := cmd.CombinedOutput(); err != nil {
			t.Fatalf("%s: %v\n%s", cmd, err, out)
		}
	}
	// Run exactly the same scenarios against both sources. For the legacy
	// fallback always start the real Go target, never the Rust "node" shim.
	for _, source := range []struct{ name, bin string }{{"rust", "node-rs/target/debug/clusterpilot"}, {"go", goBin}} {
		t.Run(source.name, func(t *testing.T) {
			t.Run("read_windows", func(t *testing.T) { windowTrial(t, source.bin) })
			t.Run("project_copies", func(t *testing.T) { projectTrial(t, source.bin) })
			t.Run("without_A", func(t *testing.T) { peerTrial(t, source.bin, goBin, "B", "C", false) })
			t.Run("reverse_grant", func(t *testing.T) { peerTrial(t, source.bin, goBin, "C", "B", false) })
			t.Run("legacy_A", func(t *testing.T) { peerTrial(t, source.bin, goBin, "A", "C", true) })
		})
	}
}

func peerCheck(t *testing.T, err error) {
	t.Helper()
	if err != nil {
		t.Fatal(err)
	}
}
func peerWrite(t *testing.T, dir, name string, data []byte) string {
	t.Helper()
	path := filepath.Join(dir, name)
	peerCheck(t, os.WriteFile(path, data, 0600))
	return path
}
func peerCert(t *testing.T, dir, name string) ([]byte, string) {
	t.Helper()
	pub, key, err := ed25519.GenerateKey(rand.Reader)
	peerCheck(t, err)
	cert := &x509.Certificate{SerialNumber: big.NewInt(1), DNSNames: []string{name}, NotBefore: time.Now().Add(-time.Hour), NotAfter: time.Now().Add(time.Hour), ExtKeyUsage: []x509.ExtKeyUsage{x509.ExtKeyUsageServerAuth}}
	der, err := x509.CreateCertificate(rand.Reader, cert, cert, pub, key)
	peerCheck(t, err)
	raw, err := x509.MarshalPKCS8PrivateKey(key)
	peerCheck(t, err)
	return pem.EncodeToMemory(&pem.Block{Type: "CERTIFICATE", Bytes: der}), peerWrite(t, dir, "key.pem", pem.EncodeToMemory(&pem.Block{Type: "PRIVATE KEY", Bytes: raw}))
}
func peerAddress(t *testing.T) string {
	l, err := net.Listen("tcp", "127.0.0.1:0")
	peerCheck(t, err)
	defer l.Close()
	return l.Addr().String()
}
func startPeer(t *testing.T, bin, role, addr, dir string, config any) func() {
	t.Helper()
	data, err := json.Marshal(config)
	peerCheck(t, err)
	cmd := exec.Command(bin, role, peerWrite(t, dir, "config.json", data))
	cmd.Stderr = os.Stderr
	peerCheck(t, cmd.Start())
	done := make(chan error, 1)
	go func() { done <- cmd.Wait(); close(done) }()
	stopped := false
	stop := func() {
		if !stopped {
			stopped = true
			_ = cmd.Process.Kill()
			<-done
		}
	}
	t.Cleanup(stop)
	for deadline := time.Now().Add(10 * time.Second); time.Now().Before(deadline); {
		select {
		case err := <-done:
			t.Fatalf("%s exited during startup: %v", role, err)
		case <-time.After(15 * time.Millisecond):
		}
		if conn, err := net.DialTimeout("tcp", addr, 100*time.Millisecond); err == nil {
			conn.Close()
			return stop
		}
	}
	t.Fatalf("timeout starting %s", role)
	return nil
}

func peerTrial(t *testing.T, controllerBin, goBin, src, dst string, legacy bool) {
	local, remote := t.TempDir(), t.TempDir()
	hostname, err := os.Hostname()
	peerCheck(t, err)
	name := "cp-" + dst + ".invalid"
	cert, key := peerCert(t, remote, name)
	addr := peerAddress(t)
	_, port, err := net.SplitHostPort(addr)
	peerCheck(t, err)
	nodeLog := filepath.Join(remote, "audit.jsonl")
	node := map[string]any{"listen": addr, "audit_file": nodeLog, "cert_file": peerWrite(t, remote, "cert.pem", cert), "key_file": key}
	target := nodeConfig{Endpoint: "https://" + name + ":" + port, CAFile: peerWrite(t, local, "ca.pem", cert), PrivateIP: "127.0.0.1"}
	cfg := controllerConfig{Listen: peerAddress(t), Audit: filepath.Join(local, "audit.jsonl"), Agents: map[string]agentConfig{}}
	secret := func() string {
		var buf [32]byte
		_, err := rand.Read(buf[:])
		peerCheck(t, err)
		return hex.EncodeToString(buf[:])
	}
	tokens := map[string]string{}
	addAgent := func(id string, allow bool) {
		tokens[id] = secret()
		a := agentConfig{TokenFile: peerWrite(t, local, id, []byte(tokens[id]))}
		if allow {
			a.Nodes = []string{dst}
			if !legacy {
				a.ResourceNodes = []string{dst}
			}
		}
		cfg.Agents[id] = a
	}
	primary := "build"
	var builder map[string]any
	if legacy {
		primary = "management"
		addAgent(primary, true)
		token := []byte(secret())
		target.TokenFile = peerWrite(t, local, "service", token)
		node["token_file"] = peerWrite(t, remote, "service", token)
	} else {
		cfg.Source = src
		target.AgentTokens = map[string]string{}
		node["node"], node["version"] = dst, 1
		addAgent("local-denied", false)
		var callers []map[string]any
		for _, id := range []string{primary, "remote-denied", "expired"} {
			addAgent(id, true)
			token := []byte(secret())
			target.AgentTokens[id] = peerWrite(t, local, id+".service", token)
			caller := map[string]any{"source": src, "agent": id, "token_file": peerWrite(t, remote, id+".service", token), "read_hostname": id != "remote-denied"}
			if id == "expired" {
				caller["expires_unix"] = time.Now().Unix() - 60
			}
			if id == primary {
				builder = caller
				builder["read_hostname"] = src == "B"
				builder["read_resources"] = true
			}
			callers = append(callers, caller)
		}
		node["callers"] = callers
	}
	cfg.Nodes = map[string]nodeConfig{dst: target}
	startTarget := func() func() {
		return startPeer(t, "node-rs/target/debug/clusterpilot-node", "node", addr, remote, node)
	}
	startSource := func() func() { return startPeer(t, controllerBin, "controller", cfg.Listen, local, cfg) }
	stopTarget := startTarget()
	stopSource := startSource()
	client := &http.Client{Timeout: 12 * time.Second}
	seen := map[string]bool{}
	query := func(id string, status int, forward bool) {
		t.Helper()
		before := len(events(t, nodeLog))
		var reply struct {
			sample
			Error string
			Node  string
		}
		get(t, client, "http://"+cfg.Listen+"/v1/nodes/"+dst+"/hostname", tokens[id], status, &reply)
		if !isHex(reply.RequestID, 16) || seen[reply.RequestID] || reply.Node != dst {
			t.Fatalf("invalid response %+v", reply)
		}
		seen[reply.RequestID] = true
		result := "ok"
		if status == 403 {
			result = "forbidden"
			if reply.Error != result || reply.Hostname != "" || !reply.SampledAt.IsZero() {
				t.Fatal(reply)
			}
		} else if reply.Hostname != hostname || reply.SampledAt.IsZero() {
			t.Fatal("invalid sample")
		}
		check := func(log string, count int, agent, nodeID string) {
			t.Helper()
			rows := events(t, log)
			if len(rows) != count {
				t.Fatalf("%s: got %d records, want %d", log, len(rows), count)
			}
			e := rows[count-1]
			if e.RequestID != reply.RequestID || e.Result != result || e.Source != src || e.Agent != agent || e.Node != nodeID || e.Action != "hostname" || e.Hostname != reply.Hostname {
				t.Fatalf("mismatched audit for %s in %s", reply.RequestID, log)
			}
			if status == 200 && (e.SampledAt == nil || !e.SampledAt.Equal(reply.SampledAt)) || status != 200 && e.SampledAt != nil {
				t.Fatal("unexpected audit sample")
			}
		}
		check(cfg.Audit, len(seen), id, dst)
		if !forward {
			if len(events(t, nodeLog)) != before {
				t.Fatal("locally denied request reached target")
			}
		} else if legacy {
			check(nodeLog, before+1, "controller", "")
		} else {
			check(nodeLog, before+1, id, dst)
		}
		t.Logf("%s -> %s %s %s forwarded=%t request_id=%s", src, dst, id, result, forward, reply.RequestID)
	}
	if legacy {
		query(primary, 200, true)
		// The regular Rust binary must never expose the opt-in task fixture.
		upstream, err := newUpstream(target, readToken)
		peerCheck(t, err)
		resp, err := upstream.client.Get("https://" + name + ":" + port + "/v1/lab/tasks/" + hex.EncodeToString(make([]byte, 16)))
		peerCheck(t, err)
		resp.Body.Close()
		if resp.StatusCode != http.StatusNotFound {
			t.Fatalf("regular target unexpectedly exposes test tasks: %d", resp.StatusCode)
		}
		// Keep the original A on its own identity. A peer grant uses a separate
		// token and must stay revoked even if only the target rolls back to Go.
		stopTarget()
		base := listenerConfig{Listen: addr, Audit: nodeLog, TokenFile: node["token_file"].(string),
			CertFile: node["cert_file"].(string), KeyFile: key}
		peerToken := secret()
		peer := map[string]any{"source": "B", "agent": "build", "read_hostname": true,
			"token_file": peerWrite(t, remote, "build.service", []byte(peerToken))}
		node["callers"] = []map[string]any{peer}
		node["node"], node["version"] = dst, 1
		stopTarget = startTarget()
		checkPeer := func(status int) {
			t.Helper()
			id := secret()[:32]
			req, err := http.NewRequest("GET", upstream.url, nil)
			peerCheck(t, err)
			req.Header.Set(requestIDHeader, id)
			req.Header.Set("Authorization", "Bearer "+peerToken)
			resp, err := upstream.client.Do(req)
			peerCheck(t, err)
			defer resp.Body.Close()
			var reply sample
			peerCheck(t, json.NewDecoder(resp.Body).Decode(&reply))
			if resp.StatusCode != status || reply.RequestID != id {
				t.Fatalf("expected %d with matching request ID, got %d", status, resp.StatusCode)
			}
			rows := events(t, nodeLog)
			last := rows[len(rows)-1]
			if last.RequestID != id || last.Hostname != reply.Hostname ||
				(status == 200 && (last.Hostname != hostname || last.SampledAt == nil)) ||
				(status != 200 && (last.Hostname != "" || last.SampledAt != nil || !reply.SampledAt.IsZero())) {
				t.Fatal("rollback audit mismatch")
			}
			t.Logf("B -> C during target switch status=%d request_id=%s", status, id)
		}
		checkPeer(200)
		stopTarget()
		peer["read_hostname"], node["version"] = false, 2
		stopTarget = startTarget()
		checkPeer(403)
		stopTarget()
		stopGo := startPeer(t, goBin, "node", addr, remote, base)
		checkPeer(401)
		getLegacy := func() {
			t.Helper()
			var reply sample
			get(t, client, "http://"+cfg.Listen+"/v1/nodes/"+dst+"/hostname", tokens[primary], 200, &reply)
			localEvents := events(t, cfg.Audit)
			targetEvents := events(t, nodeLog)
			for _, end := range []event{localEvents[len(localEvents)-1], targetEvents[len(targetEvents)-1]} {
				if reply.Hostname != hostname || !isHex(reply.RequestID, 16) || end.RequestID != reply.RequestID ||
					end.Result != "ok" || end.SampledAt == nil || !end.SampledAt.Equal(reply.SampledAt) {
					t.Fatal("original A path lost during target switch")
				}
			}
			t.Logf("A -> C retained after target switch request_id=%s", reply.RequestID)
		}
		getLegacy()
		stopGo()
		startTarget()
		checkPeer(403)
		getLegacy()
		return
	}
	updateGrant := func(allow bool, version int) {
		stopTarget()
		builder["read_hostname"] = allow
		node["version"] = version
		stopTarget = startTarget()
	}
	if src == "C" {
		query(primary, 403, true)
		updateGrant(true, 2)
	}
	query(primary, 200, true)
	query("local-denied", 403, false)
	query("remote-denied", 403, true)
	query("expired", 403, true)
	stopSource()
	startSource()
	query(primary, 200, true)
	stopTarget()
	stopTarget = startTarget()
	query(primary, 200, true)
	updateGrant(false, 3)
	query(primary, 403, true)
	stopTarget()
	rejectConfig := func(message string) {
		t.Helper()
		data, err := json.Marshal(node)
		peerCheck(t, err)
		ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
		defer cancel()
		cfg := peerWrite(t, remote, "config.json", data)
		cmd := exec.CommandContext(ctx, "node-rs/target/debug/clusterpilot-node", "node", cfg)
		output, err := cmd.CombinedOutput()
		if err == nil || !strings.Contains(string(output), message) {
			t.Fatalf("expected startup rejection %q, got %v and %s", message, err, output)
		}
	}
	builder["read_hostname"] = true
	node["version"] = 2
	rejectConfig("policy node or version contradicts applied policy")
	node["version"] = 3
	rejectConfig("different grants reuse an applied policy version")
	callers := node["callers"]
	delete(node, "callers")
	delete(node, "version")
	node["token_file"] = builder["token_file"]
	rejectConfig("a versioned policy was already applied to this node")
	delete(node, "token_file")
	node["callers"] = callers
	node["version"] = 4
	occupied, err := net.Listen("tcp", addr)
	peerCheck(t, err)
	defer occupied.Close()
	rejectConfig("AddrInUse")
	peerCheck(t, occupied.Close())
	node["version"] = 3
	builder["read_hostname"] = false
	startTarget()
	query(primary, 403, true)
	// Hostname has been revoked. Resource reads are a separate action.
	base := "http://" + cfg.Listen + "/v1/"
	for _, id := range []string{"local-denied", "remote-denied", "expired", primary} {
		before := len(events(t, nodeLog))
		status := 403
		if id == primary {
			status = 200
		}
		var result capacitySample
		get(t, client, base+"nodes/"+dst+"/resources", tokens[id], status, &result)
		if !isHex(result.RequestID, 16) || result.Node != dst || (status == 200) != result.valid(time.Now()) {
			t.Fatalf("bad capacity response for %s", id)
		}
		rows := events(t, nodeLog)
		if id == "local-denied" {
			if len(rows) != before {
				t.Fatal("resource query reached target")
			}
			continue
		}
		last := rows[len(rows)-1]
		if len(rows) != before+1 || last.RequestID != result.RequestID || last.Action != "resources" || last.Agent != id ||
			(status == 403 && last.Resources != nil) || (status == 200 && (last.Resources == nil || *result.Resources != *last.Resources)) {
			t.Fatal("resource audit mismatch")
		}
		var out struct{ Nodes []candidate }
		get(t, client, base+"candidates?cpu_threads=1", tokens[id], 200, &out)
		if len(out.Nodes) != 1 || out.Nodes[0].RequestID != result.RequestID || (out.Nodes[0].Reason == "fits") != (status == 200) {
			t.Fatal("candidates did not respect the caller's own observation")
		}
		t.Logf("%s -> %s %s resources status=%d request_id=%s", src, dst, id, status, result.RequestID)
	}
	t.Logf("%s rejected lower, conflicting and unversioned grants, then kept the revocation after restart", dst)
}
