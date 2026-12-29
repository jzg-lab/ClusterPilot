package main

import (
	"bytes"
	"encoding/base64"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"os"
	"strings"
	"sync/atomic"
	"testing"
	"time"
)

func TestAssistantCatalog(t *testing.T) {
	if os.Getenv("CP_FLEET_BROWSER") != "1" {
		t.Skip("requires clusterpilot-services")
	}
	g := newGateway("", "")
	secrets, reports := testFleet(t, g)
	now := time.Now()
	login, err := g.sessions.exchange(g.sessions.issue(now), "local", false, signIn{}, now)
	if err != nil {
		t.Fatal(err)
	}
	post := func(path, token, body string, owner bool, status int) []byte {
		t.Helper()
		r := httptest.NewRequest("POST", origin+path, strings.NewReader(body))
		r.URL.Scheme, r.URL.Host = "", ""
		r.Header.Set("Content-Type", "application/json")
		if path != "/mcp" || owner {
			r.Header.Set("Origin", origin)
		}
		if owner {
			r.AddCookie(&http.Cookie{Name: sessionName, Value: login})
		}
		if token != "" {
			r.Header.Set("Authorization", "Bearer "+token)
		}
		w := httptest.NewRecorder()
		g.ServeHTTP(w, r)
		if w.Code != status || w.Header().Get("Cache-Control") != "private, no-store" {
			t.Fatalf("%s: got %d, want %d", path, w.Code, status)
		}
		return w.Body.Bytes()
	}
	manage := func(body string) []byte { return post("/api/assistant", "", body, true, 200) }
	grant := func(details string) (string, string) {
		t.Helper()
		raw := manage(`{"op":"grant","device":31,"seconds":600,"client":"Codex","services":` + details + `}`)
		var v struct{ ID, Token string }
		if json.Unmarshal(raw, &v) != nil || len(v.Token) != 64 || len(v.ID) != 32 {
			t.Fatal("missing grant")
		}
		return v.ID, v.Token
	}
	post("/api/assistant", "", `{"op":"grants"}`, false, 401)
	if !bytes.Contains(manage(`{"op":"grant","device":21,"client":"Codex","seconds":600,"services":false}`), []byte("denied")) {
		t.Fatal("unlisted device")
	}
	if !bytes.Contains(manage(`{"op":"grant","device":31,"client":"Codex","seconds":86401,"services":false}`), []byte("denied")) {
		t.Fatal("invalid duration")
	}
	_, limited := grant("false")
	id, secret := grant("true")
	const init = `{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"test","version":"1"}}}`
	const tools = `{"jsonrpc":"2.0","id":2,"method":"tools/list"}`
	const list = `{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"list_services","arguments":{}}}`
	post("/mcp", secret, init, true, 403)
	post("/mcp", strings.Repeat("1", 64), init, false, 401)
	post("/mcp", secret, `{"jsonrpc":"2.0","method":"notifications/initialized"}`, false, 202)
	check := func(key, body string, want string) []byte {
		t.Helper()
		data := post("/mcp", key, body, false, 200)
		if !bytes.Contains(data, []byte(want)) {
			t.Fatalf("missing %s", want)
		}
		return data
	}
	check(secret, init, "2025-06-18")
	if bytes.Contains(check(limited, tools, "device_overview"), []byte("list_services")) {
		t.Fatal("wrong tools")
	}
	check(limited, list, "-32602")
	overview := check(limited, strings.Replace(list, "list_services", "device_overview", 1), "scope_note")
	if bytes.Contains(overview, []byte("services")) {
		t.Fatal("overview contained detail field")
	}
	check(secret, tools, "list_services")
	check(secret, strings.Replace(list, `"arguments":{}`, `"arguments":{"device":32}`, 1), "-32602")
	check(secret, strings.Replace(list, "list_services", "inspect", 1), "-32602")
	g.fleet.reader.stop()
	page := check(secret, list, "gallery")
	for _, field := range []string{"identity", "last_request", "batch-B", "evidence", "ownerB", "schedule", "registered-", "observed_secret", "request_id", "revision"} {
		if bytes.Contains(page, []byte(field)) {
			t.Fatalf("leaked %s", field)
		}
	}
	grants := manage(`{"op":"grants"}`)
	if bytes.Contains(grants, []byte(secret)) || bytes.Contains(grants, []byte(`"last_read":null`)) {
		t.Fatal("credential or no last read")
	}
	filtered := check(secret, strings.Replace(list, `"arguments":{}`, `"arguments":{"source":"compose","scope":"gallery","role":"web"}`, 1), "gallery")
	if bytes.Contains(filtered, []byte("gallery-studio")) || bytes.Contains(filtered, []byte("redis")) {
		t.Fatal("filter mixed projects")
	}
	issueLive := func(op string) (string, string) {
		raw := manage(`{"op":"grant","client":"Orca","seconds":600,"device":31,"services":true,"live":"` + op + `"}`)
		var v struct{ ID, Token string }
		if json.Unmarshal(raw, &v) != nil || len(v.Token) != 64 {
			t.Fatal("live grant")
		}
		return v.ID, v.Token
	}
	for _, body := range []string{
		`{"op":"grant","client":"Orca","seconds":600,"device":31,"services":false,"live":"inspect_device"}`,
		`{"op":"grant","client":"Orca","seconds":600,"device":31,"services":true,"live":"shell"}`,
		`{"op":"grant","client":"管理员","seconds":600,"device":31,"services":false}`,
		`{"op":"grant","client":"Orca","seconds":600,"device":31,"services":false,"live":"assign_project"}`,
	} {
		if !bytes.Contains(manage(body), []byte("denied")) {
			t.Fatal("bad live grant accepted")
		}
	}
	inspect := strings.Replace(list, "list_services", "inspect_device", 1)
	capacity := strings.Replace(list, "list_services", "read_capacity", 1)
	status := strings.Replace(list, "list_services", "action_status", 1)
	// One shared conversation. Only its grant reaches the private UI channel.
	{
		menu := make(chan string, 1)
		ui := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
			menu <- r.Header.Get("X-ClusterPilot-Services")
			respondJSON(w, map[string]bool{"accepted": true})
		}))
		defer ui.Close()
		g.backend = ui.URL
		chat := func() string {
			t.Helper()
			post("/api/chat/send", "", `{"prompt":"我的服务"}`, true, 200)
			return <-menu
		}
		if chat() != origin+"/mcp" || bytes.Contains(manage(`{"op":"chat"}`), []byte("token")) {
			t.Fatal("external grants must not reach chat")
		}
		authorize := func(device string) string {
			t.Helper()
			body := manage(`{"op":"grant","device":` + device + `,"seconds":600,"client":"管理员","services":true,"live":"assign_project"}`)
			var grant struct{ ID string }
			if bytes.Contains(body, []byte("token")) || json.Unmarshal(body, &grant) != nil || len(grant.ID) != 32 {
				t.Fatal("administrator grant must not expose credentials")
			}
			return grant.ID
		}
		open := func(node string) string {
			t.Helper()
			var key struct{ Node, Token string }
			encoded, ok := strings.CutPrefix(chat(), origin+"/mcp ")
			raw, err := base64.StdEncoding.DecodeString(encoded)
			if !ok || err != nil || json.Unmarshal(raw, &key) != nil || key.Node != node || len(key.Token) != 64 {
				t.Fatal("missing private tools")
			}
			return key.Token
		}
		choices := func(token, scope string) map[string]string {
			t.Helper()
			raw := check(token, strings.Replace(list, "{}", `{"scope":"`+scope+`"}`, 1), "services")
			var result struct {
				Result struct{ Content []struct{ Text string } }
			}
			var page struct {
				Services []struct{ Role, Choice string }
			}
			if json.Unmarshal(raw, &result) != nil || len(result.Result.Content) != 1 || json.Unmarshal([]byte(result.Result.Content[0].Text), &page) != nil {
				t.Fatal("invalid service page")
			}
			out := map[string]string{}
			for _, service := range page.Services {
				out[service.Role] = service.Choice
			}
			return out
		}
		assign := func(web, worker string) string {
			return strings.Replace(strings.Replace(list, "list_services", "assign_project", 1), "{}", `{"project":"相册","create":true,"services":["`+web+`","`+worker+`"]}`, 1)
		}
		authorize("32")
		old := open("C")
		foreign := choices(old, "gallery")["web"]
		adminID := authorize("31")
		admin := open("B")
		post("/mcp", old, tools, false, 401)
		check(admin, strings.Replace(list, "{}", `{"role":"web"}`, 1), "-32602")
		check(admin, strings.Replace(list, "list_services", "device_overview", 1), "coverage")
		if bytes.Contains(check(admin, list, "gallery"), []byte("coverage")) {
			t.Fatal("device counts mixed into filtered service results")
		}
		rows := choices(admin, "gallery")
		if len(rows["worker"]) != 32 || len(foreign) != 32 || rows["migrate"] != "" || choices(secret, "gallery")["worker"] != "" {
			t.Fatal("unexpected references")
		}
		apply := assign(rows["web"], rows["worker"])
		check(secret, apply, "-32602")
		check(admin, assign(foreign, rows["worker"]), `"isError":true`)
		check(admin, assign(rows["web"], choices(admin, "gallery-studio")["redis"]), `"isError":true`)
		check(admin, assign(rows["web"], rows["web"]), `"isError":true`)
		check(admin, strings.Replace(apply, "true", "false", 1), `"isError":true`)
		check(admin, status, `started\":null`)
		_, external := issueLive("assign_project")
		before := choices(external, "gallery")
		check(external, apply, `"isError":true`)
		applied := check(admin, apply, "request_id")
		check(admin, apply, "-32602")
		g.fleet.reader.stop()
		again := open("B")
		post("/mcp", admin, list, false, 401)
		receipt := check(again, status, "receipt")
		var history struct {
			Grants []struct{ ID, Receipt, Outcome string }
		}
		if json.Unmarshal(manage(`{"op":"grants"}`), &history) != nil {
			t.Fatal("grant history")
		}
		var verified bool
		for _, row := range history.Grants {
			if row.ID == adminID && row.Outcome == "ok" && len(row.Receipt) == 32 &&
				bytes.Contains(applied, []byte(row.Receipt)) && bytes.Contains(receipt, []byte(row.Receipt)) {
				verified = true
			}
		}
		if !verified {
			t.Fatal("assignment receipt not confirmed")
		}
		check(again, apply, "-32602")
		if bytes.Contains(check(again, tools, "action_status"), []byte("assign_project")) {
			t.Fatal("reissued a spent action")
		}
		for _, role := range []string{"worker", "web"} {
			check(secret, strings.Replace(list, "{}", `{"scope":"gallery","role":"`+role+`"}`, 1), "相册")
		}
		// The rows below never changed. References from the previous graph revision still expire.
		attach := func(items map[string]string) string {
			return strings.Replace(assign(items["backend"], items["redis"]), "true", "false", 1)
		}
		check(external, attach(before), `"isError":true`)
		after := choices(external, "gallery")
		if after["web"] != "" || after["worker"] != "" || after["backend"] == before["backend"] {
			t.Fatal("stale or already assigned choices")
		}
		check(external, assign(after["backend"], after["redis"]), `"isError":true`)
		check(external, attach(after), "request_id")
		if choices(again, "gallery")["backend"] != "" {
			t.Fatal("newly linked service still assignable")
		}
		check(secret, strings.Replace(list, "{}", `{"scope":"gallery","role":"backend"}`, 1), "相册")
		manage(`{"op":"revoke","id":"` + adminID + `"}`)
		post("/mcp", again, tools, false, 401)
		if chat() != origin+"/mcp" {
			t.Fatal("revoked chat tools returned")
		}
	}
	check(secret, inspect, "-32602")
	_, once := issueLive("inspect_device")
	check(once, tools, "inspect_device")
	check(once, capacity, "-32602")
	check(once, strings.Replace(inspect, "{}", `{"node":"C"}`, 1), "-32602")
	seen := make(chan string, 1)
	go func() {
		job := collectorRequest(g, "B", secrets["B"], "wait", nil)
		var j inventoryJob
		if job.Code != 200 || json.Unmarshal(job.Body.Bytes(), &j) != nil {
			seen <- ""
			return
		}
		reports["B"]["observed"] = time.Now().Unix()
		body, _ := json.Marshal(map[string]any{"request_id": j.ID, "services": reports["B"]})
		if collectorRequest(g, "B", secrets["B"], "receipt", body).Code != 204 {
			seen <- ""
			return
		}
		seen <- j.ID
	}()
	res := check(once, inspect, "request_id")
	if id := <-seen; id == "" || !bytes.Contains(res, []byte(id)) {
		t.Fatal("wrong receipt")
	}
	g.fleet.reader.stop()
	check(once, status, "receipt")
	check(once, inspect, "-32602")
	if bytes.Contains(check(once, tools, "action_status"), []byte("inspect_device")) {
		t.Fatal("used capability remained")
	}
	// Revoke while waiting for the collector. Its next poll must receive no task.
	waitingID, pending := issueLive("inspect_device")
	result := make(chan int, 1)
	go func() {
		r := httptest.NewRequest("POST", origin+"/mcp", strings.NewReader(inspect))
		r.URL.Host, r.URL.Scheme = "", ""
		r.Header.Set("Authorization", "Bearer "+pending)
		r.Header.Set("Content-Type", "application/json")
		w := httptest.NewRecorder()
		g.ServeHTTP(w, r)
		result <- w.Code
	}()
	peer := g.fleet.byNode["B"].peer
	for deadline := time.Now().Add(3 * time.Second); ; {
		peer.mu.Lock()
		waiting := peer.pending != nil
		peer.mu.Unlock()
		if waiting {
			break
		}
		if time.Now().After(deadline) {
			t.Fatal("collector not requested")
		}
		time.Sleep(10 * time.Millisecond)
	}
	manage(`{"op":"revoke","id":"` + waitingID + `"}`)
	if collectorRequest(g, "B", secrets["B"], "wait", nil).Code != 204 || <-result != 401 {
		t.Fatal("dispatched after revoke")
	}
	var calls atomic.Int32
	backend := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		var req map[string]string
		if r.URL.Path != "/api/resources" || r.Header.Get("Cookie") != "" || r.Header.Get("Authorization") != "Bearer test" || json.NewDecoder(r.Body).Decode(&req) != nil || len(req) != 1 || req["node"] != "B" {
			t.Error("unexpected request")
			w.WriteHeader(403)
			return
		}
		n := calls.Add(1)
		row := map[string]any{"node": "B", "request_id": strings.Repeat("a", 32), "sampled_at": time.Now(), "private": "test-hidden", "resources": map[string]any{"memory_total_bytes": 3000, "memory_available_bytes": 1234, "disk_total_bytes": 7000, "disk_available_bytes": 3000, "os": "linux", "arch": "x86_64", "cpu_threads": 4, "path": "test-hidden"}}
		if n == 2 {
			row["node"] = "C"
		}
		if n == 3 {
			delete(row, "request_id")
		}
		if n == 4 {
			row["sampled_at"] = time.Now().Add(-time.Hour)
		}
		respondJSON(w, row)
	}))
	defer backend.Close()
	g.backend, g.secret = backend.URL, "test"
	for i := 1; i <= 4; i++ {
		_, once = issueLive("read_capacity")
		want := "1234"
		if i > 1 {
			want = `"isError":true`
		}
		if raw := check(once, capacity, want); bytes.Contains(raw, []byte("test-hidden")) || i > 1 && bytes.Contains(raw, []byte("1234")) {
			t.Fatal("unverified or unexpected fields")
		}
		if i == 1 {
			check(once, status, strings.Repeat("a", 32))
		} else {
			check(once, status, "unconfirmed")
		}
		check(once, capacity, "-32602")
	}
	if calls.Load() != 4 {
		t.Fatal("live read repeated")
	}
	manage(`{"op":"revoke","id":"` + id + `"}`)
	post("/mcp", secret, list, false, 401)
	check(limited, tools, "device_overview")
	if err := os.Remove(g.fleet.readyFile); err != nil {
		t.Fatal(err)
	}
	post("/mcp", limited, tools, false, 503)
	post("/api/assistant", "", `{"op":"grants"}`, true, 503)
}
