//go:build peer

package main

import (
	"bytes"
	"context"
	"encoding/json"
	"net"
	"net/http"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

// Use the default binaries, a real local Git checkout, and a new TLS identity.
// Only the Git fixture writer invokes git. Neither ClusterPilot service needs it.
func projectTrial(t *testing.T, controllerBin string) {
	local, remote := t.TempDir(), t.TempDir()
	checkout, err := filepath.EvalSymlinks(t.TempDir())
	peerCheck(t, err)
	git := func(args ...string) string {
		t.Helper()
		cmd := exec.Command("git", append([]string{"-C", checkout, "-c", "user.email=dev@example.invalid", "-c", "user.name=Fixture"}, args...)...)
		cmd.Env = []string{"HOME=" + local, "PATH=" + os.Getenv("PATH"), "GIT_CONFIG_NOSYSTEM=1", "GIT_CONFIG_GLOBAL=/dev/null", "LC_ALL=C"}
		out, err := cmd.CombinedOutput()
		if err != nil {
			t.Fatalf("fixture %v: %s", args, out)
		}
		return strings.TrimSpace(string(out))
	}
	git("init", "-q", "-b", "main")
	const label = "ClusterPilot"
	cert, key := peerCert(t, remote, "cp-mac.invalid")
	addr := peerAddress(t)
	_, port, err := net.SplitHostPort(addr)
	peerCheck(t, err)
	log := filepath.Join(remote, "audit.jsonl")
	locations := map[string]string{label: checkout, "Other": checkout + "/absent"}
	node := map[string]any{"node": "Mac", "listen": addr, "audit_file": log, "cert_file": peerWrite(t, remote, "cert.pem", cert), "key_file": key, "version": 1, "projects": locations}
	client := &http.Client{Timeout: 12 * time.Second}
	up := nodeConfig{Endpoint: "https://cp-mac.invalid:" + port, CAFile: peerWrite(t, local, "ca.pem", cert), PrivateIP: "127.0.0.1", AgentTokens: map[string]string{}}
	cfg := controllerConfig{Source: "A", Listen: peerAddress(t), Audit: filepath.Join(local, "audit.jsonl"), Agents: map[string]agentConfig{}}
	tokens := map[string]string{}
	var callers []map[string]any
	for i, name := range []string{"management", "denied", "expired", "local"} {
		token := strings.Repeat(string(rune('a'+i)), 64)
		tokens[name] = token
		a := agentConfig{TokenFile: peerWrite(t, local, name, []byte(token))}
		if name != "local" {
			a.ProjectNodes = map[string][]string{label: {"Mac", "Mac"}, "Other": {"Mac"}}
			svc := []byte(strings.Repeat(string(rune('1'+i)), 64))
			up.AgentTokens[name] = peerWrite(t, local, name+".service", svc)
			caller := map[string]any{"source": "A", "agent": name, "token_file": peerWrite(t, remote, name+".service", svc)}
			if name != "denied" {
				caller["read_projects"] = []string{label, "Other"}
			}
			if name == "expired" {
				caller["expires_unix"] = time.Now().Unix() - 1
			}
			callers = append(callers, caller)
		}
		cfg.Agents[name] = a
	}
	node["callers"] = callers
	cfg.Nodes = map[string]nodeConfig{"Mac": up}
	const binary = "node-rs/target/debug/clusterpilot-node"
	startTarget := func() func() { return startPeer(t, binary, "node", addr, remote, node) }
	startSource := func() func() { return startPeer(t, controllerBin, "controller", cfg.Listen, local, cfg) }
	stopTarget, stopSource := startTarget(), startSource()
	root := "http://" + cfg.Listen + "/v1/"
	type response struct {
		projectSample
		Error       string     `json:"error"`
		LastSuccess *time.Time `json:"last_success_at"`
	}
	check := func(name, path string, status int, wantError string, forwarded bool) response {
		t.Helper()
		before := len(events(t, log))
		var r response
		get(t, client, root+path, tokens[name], status, &r)
		if r.Error != wantError || !isHex(r.RequestID, 16) || (status == 200) != (r.Revision != nil && !r.SampledAt.IsZero()) {
			t.Fatalf("unexpected response %+v", r)
		}
		sent, received := events(t, cfg.Audit), events(t, log)
		var p = label
		if strings.Contains(path, "Other/") {
			p = "Other"
		}
		source := sent[len(sent)-1]
		if source.RequestID != r.RequestID || source.Project != p || source.Agent != name || source.Action != projectAction {
			t.Fatalf("source mismatch %+v", source)
		}
		if !forwarded {
			if len(received) != before {
				t.Fatal("unexpected delivery")
			}
		} else {
			if len(received) != before+1 {
				t.Fatal("wrong target count")
			}
			target := received[before]
			if target.RequestID != r.RequestID || target.Source != "A" || target.Agent != name || target.Node != "Mac" || target.Action != projectAction || target.Project != p || target.Result != source.Result {
				t.Fatalf("audit mismatch %+v", target)
			}
			if status == 200 {
				if target.SampledAt == nil || !r.SampledAt.Equal(*target.SampledAt) || target.Revision == nil || source.Revision == nil || target.Revision.Commit != r.Revision.Commit || source.Revision.Commit != r.Revision.Commit {
					t.Fatal("sample mismatch")
				}
			} else if target.Revision != nil || target.SampledAt != nil || source.Revision != nil || source.SampledAt != nil {
				t.Fatal("failure included a revision")
			}
		}
		return r
	}
	const current = "projects/ClusterPilot/revision"
	check("management", current, 503, "project_unavailable", true)
	git("commit", "--allow-empty", "-qm", "initial")
	head := git("rev-parse", "HEAD")
	sample := check("management", current, 200, "", true)
	if sample.Node != "Mac" || sample.Project != label || sample.Revision.Branch == nil || *sample.Revision.Branch != "main" || sample.Revision.Commit != head {
		t.Fatal(sample)
	}
	check("local", current, 403, "forbidden", false)
	for _, name := range []string{"denied", "expired"} {
		check(name, current, 403, "forbidden", true)
	}
	get(t, client, root+"nodes/Mac/hostname", tokens["management"], 403, &failure{})
	get(t, client, root+"nodes/Mac/resources", tokens["management"], 403, &failure{})
	if check("management", "projects/Other/revision", 503, "project_unavailable", true).LastSuccess != nil {
		t.Fatal("another project's history leaked")
	}
	git("switch", "-qc", "release/alpha")
	git("commit", "--allow-empty", "-qm", "new")
	git("pack-refs", "--all")
	packed := check("management", "nodes/Mac/"+current, 200, "", true)
	if packed.Revision.Branch == nil || *packed.Revision.Branch != "release/alpha" || packed.Revision.Commit != git("rev-parse", "HEAD") {
		t.Fatal("wrong packed reference")
	}
	stopSource()
	stopTarget()
	startSource()
	missing := check("management", current, 502, "unreachable", false)
	if missing.LastSuccess == nil || !missing.LastSuccess.Equal(packed.SampledAt) {
		t.Fatalf("lost history on restart %+v", missing)
	}
	var listing struct{ Projects []projectLocation }
	get(t, client, root+"projects", tokens["management"], 200, &listing)
	if len(listing.Projects) != 2 || listing.Projects[0].Project != label || listing.Projects[0].LastSuccess == nil || listing.Projects[1].LastSuccess != nil {
		t.Fatal(listing)
	}
	const trail = "nodes/Mac/projects/ClusterPilot/history"
	var last projectHistory
	get(t, client, root+trail, tokens["management"], 200, &last)
	if len(last.Rows) != 4 || last.Rows[0].Result != "unreachable" || last.Rows[0].Revision != nil ||
		last.Rows[1].Change != "both_changed" || last.Rows[1].Previous != sample.RequestID ||
		last.LastSuccess == nil || last.LastSuccess.RequestID != packed.RequestID {
		t.Fatal("lost project history")
	}
	get(t, client, root+trail, "", 401, &failure{})
	get(t, client, root+trail, tokens["local"], 403, &failure{})
	get(t, client, root+trail+"?path=anything", tokens["management"], 400, &failure{})
	get(t, client, root+"nodes/C/projects/ClusterPilot/history", tokens["management"], 403, &failure{})
	var isolated projectHistory
	get(t, client, root+trail, tokens["denied"], 200, &isolated)
	if len(isolated.Rows) != 0 || isolated.LastSuccess != nil {
		t.Fatal("shared history")
	}
	stopTarget = startTarget()
	git("switch", "-q", "--detach", head)
	detached := check("management", current, 200, "", true)
	if detached.Revision.Branch != nil || detached.Revision.Commit != head {
		t.Fatal(detached)
	}
	// The narrow extension can list and query, even without the bootstrap tool.
	if _, err := os.Stat("pi/node_modules/typebox"); err == nil {
		t.Setenv("CLUSTERPILOT_AGENT_TOKEN_FILE", cfg.Agents["management"].TokenFile)
		t.Setenv("CLUSTERPILOT_CONTROLLER_PORT", strings.Split(cfg.Listen, ":")[1])
		t.Setenv("CLUSTERPILOT_PEER_ONLY", "1")
		if out, err := exec.Command("node", "pi/test-project.mjs").CombinedOutput(); err != nil {
			t.Fatalf("project extension: %v %s", err, out)
		}
	}
	stopTarget()
	reject := func(contains string) {
		t.Helper()
		data, err := json.Marshal(node)
		peerCheck(t, err)
		ctx, cancel := context.WithTimeout(context.Background(), 3*time.Second)
		defer cancel()
		out, err := exec.CommandContext(ctx, binary, "node", peerWrite(t, remote, "bad.json", data)).CombinedOutput()
		if err == nil || !bytes.Contains(out, []byte(contains)) {
			t.Fatalf("expected %s, got %s", contains, out)
		}
	}
	locations[label] = checkout + "/elsewhere"
	reject("different grants reuse")
	locations[label] = checkout
	callers[0]["read_projects"] = []string{"Unregistered"}
	reject("unknown project grant")
	callers[0]["read_projects"] = []string{"Other"}
	reject("different grants reuse")
	node["version"] = 2
	stopTarget = startTarget()
	denied := check("management", current, 403, "forbidden", true)
	var after projectHistory
	get(t, client, root+trail, tokens["management"], 200, &after)
	if len(after.Rows) > 0 || after.LastSuccess != nil {
		t.Fatal("history after refusal")
	}
	if denied.LastSuccess != nil {
		t.Fatal("included history after refusal")
	}
	stopTarget()
	node["version"] = 1
	callers[0]["read_projects"] = []string{label, "Other"}
	reject("contradicts applied policy")
	for _, path := range []string{cfg.Audit, log} {
		data, err := os.ReadFile(path)
		peerCheck(t, err)
		if bytes.Contains(data, []byte(checkout)) {
			t.Fatal("exposed checkout path")
		}
	}
}
