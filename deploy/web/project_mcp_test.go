package main

import (
	"bytes"
	"crypto/sha256"
	"encoding/json"
	"fmt"
	"net/http/httptest"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

func testProject(t *testing.T, g *gateway, checkout string) string {
	t.Helper()
	world, _ := filepath.Abs("../../node-rs/target/debug/examples/cognition_world")
	base := t.TempDir()
	ws := filepath.Join(base, "work")
	if checkout == "" {
		checkout = filepath.Join(base, "fixture")
		if err := os.MkdirAll(filepath.Join(checkout, ".git/refs/heads"), 0700); err != nil {
			t.Fatal(err)
		}
		if os.WriteFile(filepath.Join(checkout, ".git/HEAD"), []byte("ref: refs/heads/main\n"), 0600) != nil ||
			os.WriteFile(filepath.Join(checkout, ".git/refs/heads/main"), []byte(strings.Repeat("b", 40)+"\n"), 0600) != nil {
			t.Fatal("fixture")
		}
	}
	checkout, err := filepath.EvalSymlinks(checkout)
	if err != nil {
		t.Fatal(err)
	}
	cmd := exec.Command(world, "pilot", "local", ws, checkout)
	if out, err := cmd.CombinedOutput(); err != nil {
		t.Fatalf("project %v %s", err, out)
	}
	file := filepath.Join(base, "harness.json")
	if privateJSON(file, map[string]any{"binary": world, "workspace": ws, "scopes": []string{"view", "recall", "learn", "copy-101", "recall+copy-101"}}) != nil || g.enableHarness(file) != nil {
		t.Fatal("project gateway setup")
	}
	t.Cleanup(g.harness.stop)
	return ws
}

func TestProjectHarness(t *testing.T) {
	if os.Getenv("CP_HARNESS_TEST") != "1" {
		t.Skip("requires cognition_world")
	}
	g := newGateway("", "")
	real := os.Getenv("CP_TEST_CHECKOUT")
	ws := testProject(t, g, real)
	now := time.Now()
	login, err := g.sessions.exchange(g.sessions.issue(now), "owner", false, signIn{}, now)
	if err != nil {
		t.Fatal(err)
	}
	var token, session string
	send := func(method, path, body string, status int) []byte {
		t.Helper()
		r := httptest.NewRequest(method, origin+path, strings.NewReader(body))
		r.URL.Host, r.URL.Scheme = "", ""
		r.Header.Set("Content-Type", "application/json")
		if path == "/api/assistant/project" {
			r.Header.Set("Origin", origin)
			r.Header.Set("Cookie", sessionName+"="+login)
		} else {
			r.Header.Set("Authorization", "Bearer "+token)
			if session != "" {
				r.Header.Set("Mcp-Session-Id", session)
			}
		}
		w := httptest.NewRecorder()
		g.ServeHTTP(w, r)
		if w.Code != status {
			t.Fatalf("%s returned %d expected %d", path, w.Code, status)
		}
		if value := w.Header().Get("Mcp-Session-Id"); value != "" {
			session = value
		}
		return w.Body.Bytes()
	}
	owner := func(q string) []byte { return send("POST", "/api/assistant/project", q, 200) }
	issue := func(scope string) string {
		t.Helper()
		var grant struct{ Token, ID string }
		data := owner(fmt.Sprintf(`{"op":"grant","client":"Orca","scope":%q,"seconds":600}`, scope))
		if json.Unmarshal(data, &grant) != nil || len(grant.Token) != 64 {
			t.Fatal("grant failed", scope)
		}
		token, session = grant.Token, ""
		return grant.ID
	}
	const path = "/mcp/project"
	const init = `{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"test","version":"1"}}}`
	const list = `{"jsonrpc":"2.0","id":2,"method":"tools/list"}`
	start := func() string {
		t.Helper()
		send("POST", path, init, 200)
		if !eventID.MatchString(session) {
			t.Fatal("no session")
		}
		send("POST", path, `{"jsonrpc":"2.0","method":"notifications/initialized"}`, 202)
		return string(send("POST", path, list, 200))
	}
	seq := 10
	call := func(tool string, args map[string]any, ok bool) map[string]any {
		t.Helper()
		seq++
		if args == nil {
			args = map[string]any{}
		}
		raw, _ := json.Marshal(map[string]any{"jsonrpc": "2.0", "id": seq, "method": "tools/call", "params": map[string]any{"name": tool, "arguments": args}})
		data := send("POST", path, string(raw), 200)
		var res struct {
			Result struct {
				IsError bool
				Content []struct{ Text string }
			}
		}
		if json.Unmarshal(data, &res) != nil || len(res.Result.Content) != 1 || res.Result.IsError == ok {
			t.Fatalf("%s unexpected reply %s", tool, data)
		}
		var body map[string]any
		if err := json.Unmarshal([]byte(res.Result.Content[0].Text), &body); err != nil {
			t.Fatal(err)
		}
		return body
	}
	if !bytes.Contains(owner(`{"op":"grant","client":"MCP","scope":"release","seconds":600}`), []byte("denied")) {
		t.Fatal("unapproved scope")
	}
	if !bytes.Contains(owner(`{"op":"grant","client":"MCP","scope":"view","path":"/","seconds":600}`), []byte("error")) {
		t.Fatal("accepted path")
	}
	id := issue("copy-101")
	tools := start()
	if !strings.Contains(tools, "read_copy") || strings.Contains(tools, "write_knowledge") || strings.Contains(tools, "read_release") {
		t.Fatal("tools outside profile")
	}
	prior := session
	session = ""
	start()
	fresh := session
	session = prior
	send("POST", path, list, 404)
	session = fresh
	old := session
	session = strings.Repeat("1", 32)
	send("POST", path, list, 404)
	session = old
	overview := call("overview", nil, true)
	if duplicate := send("POST", path, `{"jsonrpc":"2.0","id":11,"method":"tools/call","params":{"name":"overview","arguments":{}}}`, 200); !bytes.Contains(duplicate, []byte("-32600")) {
		t.Fatal("duplicate accepted")
	}
	copy := overview["selected_copy"]
	if copy == nil {
		t.Fatal("missing copy")
	}
	call("explore", map[string]any{"object": copy, "direction": "outgoing"}, true)
	call("read_copy", map[string]any{"copy": "foreign-ref"}, false)
	sample := call("read_copy", map[string]any{"copy": copy}, true)
	actual := strings.Repeat("b", 40)
	if real != "" {
		raw, err := exec.Command("git", "-C", real, "rev-parse", "HEAD").Output()
		if err != nil {
			t.Fatal(err)
		}
		actual = strings.TrimSpace(string(raw))
	}
	if sample["commit"] != actual || sample["request"] == nil {
		t.Fatalf("bad receipt %v", sample)
	}
	call("finish", map[string]any{"outcome": "complete", "request": "wrong"}, false)
	end := call("finish", map[string]any{"outcome": "complete", "request": sample["request"]}, true)
	if end["outcome"] != "completed" || end["reviewed"] != true {
		t.Fatal(end)
	}
	t.Log("project grant", actual, "receipt", sample["request"], "task", end["task"])
	log, err := exec.Command(g.harness.binary, "pilot", "receipt", ws, sample["request"].(string)).Output()
	if err != nil || !bytes.Contains(log, []byte(actual)) {
		t.Fatal("target did not confirm")
	}
	if bytes.Contains(owner(`{"op":"grants"}`), []byte(token)) {
		t.Fatal("token exposed")
	}
	owner(fmt.Sprintf(`{"op":"revoke","id":%q}`, id))
	send("POST", path, list, 401)
	learn := issue("learn")
	tools = start()
	if !strings.Contains(tools, "write_knowledge") || strings.Contains(tools, "read_copy") {
		t.Fatal("incorrect write profile")
	}
	call("overview", nil, true)
	call("write_knowledge", map[string]any{"evidence": "独立测试记录", "changes": []any{map[string]any{"op": "entity", "id": "$item", "name": "仅限试验的文档", "entity": "文档"}}}, true)
	result := call("finish", map[string]any{"outcome": "complete"}, true)
	if result["activity"] != "change" {
		t.Fatal(result)
	}
	send("DELETE", path, "", 204)
	send("POST", path, list, 404)
	owner(fmt.Sprintf(`{"op":"revoke","id":%q}`, learn))
	readonly := issue("recall")
	start()
	query := call("search", map[string]any{"term": "仅限试验的文档"}, true)
	if len(query["objects"].([]any)) == 0 {
		t.Fatal("did not recall")
	}
	if os.Getenv("CP_FLEET_BROWSER") == "1" {
		testFleet(t, g)
		x := testRecovery(t, g)
		if x.g.backup.run("save", "B", 1) != nil {
			t.Fatal("backup")
		}
		x.g.backup.tick()
		if x.g.backup.plan.Last == 0 {
			t.Fatal(x.g.backup.plan.Failure)
		}
		copy, stamp, e := x.b.vault.export()
		if e != nil || stamp != x.g.backup.plan.Last {
			t.Fatal("project archive")
		}
		for _, name := range []string{"target.sqlite", "graph.sqlite"} {
			raw, err := os.ReadFile(filepath.Join(copy, name))
			if err != nil || bytes.Contains(raw, []byte(token)) || bytes.Contains(raw, []byte(fmt.Sprintf("%x", sha256.Sum256([]byte(token))))) ||
				bytes.Contains(raw, []byte(filepath.Dir(ws))) || real != "" && bytes.Contains(raw, []byte(real)) {
				t.Fatal("project credentials or checkout path in backup", name)
			}
		}
		// The operator can examine receipts in isolation. No running
		// workspace, executable path or checkout mapping comes from the vault.
		for _, name := range []string{"workspace.kind", "pilot.kind"} {
			kind, e := os.ReadFile(filepath.Join(ws, name))
			if e != nil || os.WriteFile(filepath.Join(copy, name), kind, 0600) != nil {
				t.Fatal("markers")
			}
		}
		saved, e := exec.Command(g.harness.binary, "pilot", "receipt", copy, sample["request"].(string)).Output()
		if e != nil || !bytes.Contains(saved, []byte(actual)) {
			t.Fatal("project receipt did not survive")
		}
		other := newGateway("", "")
		cfg := filepath.Join(t.TempDir(), "project.json")
		if privateJSON(cfg, map[string]any{"binary": g.harness.binary, "workspace": copy, "scopes": []string{"recall"}}) != nil || other.enableHarness(cfg) != nil {
			t.Fatal("offline review")
		}
		defer other.harness.stop()
		if data := other.harness.read([]byte("{\"access\":{\"op\":\"grants\"}}\n")); !bytes.Contains(data, []byte(`"grants":[]`)) {
			t.Fatal("active grant in restored project")
		}
		req, _ := json.Marshal(map[string]any{"key": token, "request": json.RawMessage(init)})
		if !bytes.Contains(other.harness.read(append(req, '\n')), []byte("denied")) {
			t.Fatal("old project key accepted")
		}
		call("overview", nil, true)
	}
	g.harness.stop()
	send("POST", path, list, 404)
	session = ""
	start()
	call("overview", nil, true)
	if !bytes.Contains(owner(fmt.Sprintf(`{"op":"revoke","id":%q}`, readonly)), []byte(`"revoked":true`)) {
		t.Fatal("active session did not close cleanly")
	}
	send("POST", path, list, 401)
}
