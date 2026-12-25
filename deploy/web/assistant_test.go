package main

import (
	"bytes"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"os"
	"strings"
	"testing"
	"time"
)

func TestAssistantCatalog(t *testing.T) {
	if os.Getenv("CP_FLEET_BROWSER") != "1" {
		t.Skip("requires clusterpilot-services")
	}
	g := newGateway("", "")
	testFleet(t, g)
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
	manage(`{"op":"revoke","id":"` + id + `"}`)
	post("/mcp", secret, list, false, 401)
	check(limited, tools, "device_overview")
	if err := os.Remove(g.fleet.readyFile); err != nil {
		t.Fatal(err)
	}
	post("/mcp", limited, tools, false, 503)
	post("/api/assistant", "", `{"op":"grants"}`, true, 503)
}
