package main

import (
	"bufio"
	"encoding/json"
	"encoding/pem"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"sync/atomic"
	"testing"
)

func TestFirstPhase(t *testing.T) {
	dir := t.TempDir()
	write := func(name string, data []byte) string {
		t.Helper()
		path := filepath.Join(dir, name)
		if err := os.WriteFile(path, data, 0600); err != nil {
			t.Fatal(err)
		}
		return path
	}
	open := func(name string) *journal {
		t.Helper()
		file, err := openJournal(filepath.Join(dir, name))
		if err != nil {
			t.Fatal(err)
		}
		t.Cleanup(func() { file.Close() })
		return file
	}
	allowed, denied, forward := strings.Repeat("1", 64), strings.Repeat("2", 64), strings.Repeat("3", 64)
	nodeAudit := open("b.jsonl")
	node := nodeHandler(forward, nodeAudit)
	var offline atomic.Bool
	b := httptest.NewTLSServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if offline.Load() {
			panic(http.ErrAbortHandler)
		}
		node.ServeHTTP(w, r)
	}))
	t.Cleanup(b.Close)
	owner := strings.Repeat("9", 64)
	config := controllerConfig{
		InventoryTokenFile: write("owner", []byte(owner)),
		Agents: map[string]agentConfig{
			"management": {TokenFile: write("allowed", []byte(allowed)), Nodes: []string{"B"}},
			"guest":      {TokenFile: write("denied", []byte(denied))},
		},
		Nodes: map[string]nodeConfig{"B": {
			Endpoint:  b.URL,
			CAFile:    write("b.pem", pem.EncodeToMemory(&pem.Block{Type: "CERTIFICATE", Bytes: b.Certificate().Raw})),
			TokenFile: write("forward", []byte(forward)),
		}},
	}
	startA := func() (*httptest.Server, *journal) {
		t.Helper()
		audit := open("a.jsonl")
		handler, err := config.handler(audit)
		if err != nil {
			t.Fatal(err)
		}
		server := httptest.NewServer(handler)
		t.Cleanup(server.Close)
		return server, audit
	}
	a, aAudit := startA()

	t.Run("inventory follows member registration independently of grants", func(t *testing.T) {
		path := filepath.Join(dir, "C-member")
		cc := config
		cc.Nodes = map[string]nodeConfig{"B": config.Nodes["B"]}
		candidate := config.Nodes["B"]
		candidate.MembershipFile = path
		candidate.TokenFile = write("c-token", []byte(strings.Repeat("5", 64)))
		cc.Nodes["C"] = candidate
		handler, err := cc.handler(aAudit)
		if err != nil {
			t.Fatal(err)
		}
		srv := httptest.NewServer(handler)
		defer srv.Close()
		list := func() []struct {
			ID     string
			Agents []string
		} {
			var rows []struct {
				ID     string
				Agents []string
			}
			get(t, srv.Client(), srv.URL+"/v1/inventory", owner, 200, &rows)
			return rows
		}
		get(t, srv.Client(), srv.URL+"/v1/inventory", allowed, 401, new(failure))
		if rows := list(); len(rows) != 1 || rows[0].ID != "B" {
			t.Fatal(rows)
		}
		if err := saveMember(path, membership{"C", "cp-c", strings.Repeat("0", 64), strings.Repeat("0", 32)}); err != nil {
			t.Fatal(err)
		}
		if rows := list(); len(rows) != 2 || rows[1].ID != "C" || len(rows[1].Agents) != 0 {
			t.Fatal(rows)
		}
	})
	t.Run("static identity and permissions", func(t *testing.T) {
		var listing struct {
			Agent string
			Nodes []string
		}
		get(t, a.Client(), a.URL+"/v1/nodes", allowed, http.StatusOK, &listing)
		if listing.Agent != "management" || !slices.Equal(listing.Nodes, []string{"B"}) {
			t.Fatalf("unexpected listing: %+v", listing)
		}
		get(t, a.Client(), a.URL+"/v1/nodes", denied, http.StatusOK, &listing)
		if listing.Agent != "guest" || len(listing.Nodes) != 0 {
			t.Fatalf("unexpected guest listing: %+v", listing)
		}
		var blocked failure
		get(t, a.Client(), a.URL+"/v1/nodes/B/hostname", denied, http.StatusForbidden, &blocked)
		var anonymous failure
		get(t, a.Client(), a.URL+"/v1/nodes/B/hostname", "", http.StatusUnauthorized, &anonymous)
		get(t, a.Client(), a.URL+"/v1/nodes/C/hostname", allowed, http.StatusForbidden, new(failure))
		get(t, b.Client(), b.URL+"/v1/hostname", allowed, http.StatusUnauthorized, new(failure))
		bEvents := events(t, nodeAudit.Name())
		if len(bEvents) != 1 || bEvents[0].Result != "unauthenticated" || bEvents[0].Hostname != "" {
			t.Fatalf("a denied query reached hostname collection: %+v", bEvents)
		}
		aEvents := events(t, aAudit.Name())
		if len(aEvents) != 3 || blocked.RequestID == "" || aEvents[0].RequestID != blocked.RequestID ||
			aEvents[0].Agent != "guest" || aEvents[0].Node != "B" || aEvents[0].Result != "forbidden" ||
			anonymous.RequestID == "" || aEvents[1].RequestID != anonymous.RequestID || aEvents[1].Agent != "" {
			t.Fatalf("unexpected A denial records: %+v", aEvents)
		}
	})

	t.Run("query, restart, outage, and recovery", func(t *testing.T) {
		var first sample
		get(t, a.Client(), a.URL+"/v1/nodes/B/hostname", allowed, http.StatusOK, &first)
		expectedHostname, err := os.Hostname()
		if err != nil || first.Hostname != expectedHostname || first.SampledAt.IsZero() {
			t.Fatalf("hostname sample: %+v, expected %q (%v)", first, expectedHostname, err)
		}
		a.Close()
		if err := aAudit.Close(); err != nil {
			t.Fatal(err)
		}
		tail, err := os.OpenFile(aAudit.Name(), os.O_WRONLY|os.O_APPEND, 0600)
		if err != nil {
			t.Fatal(err)
		}
		_, err = tail.WriteString(`{"request_id":`)
		if closeErr := tail.Close(); err != nil || closeErr != nil {
			t.Fatalf("write interrupted audit record: %v, %v", err, closeErr)
		}
		a, aAudit = startA()
		offline.Store(true)
		var dropped failure
		get(t, a.Client(), a.URL+"/v1/nodes/B/hostname", allowed, http.StatusBadGateway, &dropped)
		if dropped.Error != "unreachable" || dropped.LastSuccess == nil || !dropped.LastSuccess.Equal(first.SampledAt) ||
			dropped.RequestID == "" || dropped.RequestID == first.RequestID {
			t.Fatalf("unexpected outage response: %+v", dropped)
		}
		offline.Store(false)
		var recovered sample
		get(t, a.Client(), a.URL+"/v1/nodes/B/hostname", allowed, http.StatusOK, &recovered)
		if recovered.RequestID == "" || recovered.RequestID == first.RequestID || recovered.RequestID == dropped.RequestID ||
			recovered.Hostname != expectedHostname || recovered.SampledAt.Before(first.SampledAt) {
			t.Fatalf("unexpected recovery response: %+v", recovered)
		}
		for _, path := range []string{aAudit.Name(), nodeAudit.Name()} {
			var ids []string
			for _, entry := range events(t, path) {
				if entry.Result == "ok" {
					ids = append(ids, entry.RequestID)
				}
			}
			if !slices.Equal(ids, []string{first.RequestID, recovered.RequestID}) {
				t.Fatalf("%s: unexpected successful request IDs: %v", path, ids)
			}
			data, err := os.ReadFile(path)
			if err != nil || strings.Contains(string(data), allowed) ||
				strings.Contains(string(data), denied) || strings.Contains(string(data), forward) {
				t.Fatalf("failed to read audit or found a token in it: %v", err)
			}
		}
	})

	t.Run("registered Mac needs its own grant", func(t *testing.T) {
		macToken := strings.Repeat("4", 64)
		macAudit := open("mac.jsonl")
		mac := httptest.NewTLSServer(nodeHandler(macToken, macAudit))
		t.Cleanup(mac.Close)
		config.Nodes["Mac"] = nodeConfig{
			Endpoint:  mac.URL,
			CAFile:    write("mac.pem", pem.EncodeToMemory(&pem.Block{Type: "CERTIFICATE", Bytes: mac.Certificate().Raw})),
			TokenFile: write("mac.token", []byte(macToken)),
		}
		reload := func() {
			t.Helper()
			a.Close()
			if err := aAudit.Close(); err != nil {
				t.Fatal(err)
			}
			a, aAudit = startA()
		}
		reload()
		var listing struct{ Nodes []string }
		get(t, a.Client(), a.URL+"/v1/nodes", allowed, http.StatusOK, &listing)
		if !slices.Equal(listing.Nodes, []string{"B"}) {
			t.Fatalf("before Mac grant: nodes %v", listing.Nodes)
		}
		var blocked failure
		get(t, a.Client(), a.URL+"/v1/nodes/Mac/hostname", allowed, http.StatusForbidden, &blocked)
		rejections := events(t, aAudit.Name())
		if len(rejections) == 0 {
			t.Fatal("missing denial in A's audit")
		}
		last := rejections[len(rejections)-1]
		if !isHex(blocked.RequestID, 16) || last.RequestID != blocked.RequestID || last.Node != "Mac" ||
			last.Result != "forbidden" || len(events(t, macAudit.Name())) != 0 {
			t.Fatal("expected a denial on A and no request on Mac")
		}

		admin := config.Agents["management"]
		admin.Nodes = []string{"B", "Mac"}
		config.Agents["management"] = admin
		reload()
		get(t, a.Client(), a.URL+"/v1/nodes", allowed, http.StatusOK, &listing)
		if !slices.Equal(listing.Nodes, admin.Nodes) {
			t.Fatalf("after Mac grant: nodes %v", listing.Nodes)
		}
		get(t, a.Client(), a.URL+"/v1/nodes/Mac/hostname", denied, http.StatusForbidden, new(failure))
		for _, target := range []struct{ name, log string }{{"B", nodeAudit.Name()}, {"Mac", macAudit.Name()}} {
			var result sample
			get(t, a.Client(), a.URL+"/v1/nodes/"+target.name+"/hostname", allowed, http.StatusOK, &result)
			for _, path := range []string{aAudit.Name(), target.log} {
				records := events(t, path)
				if len(records) == 0 {
					t.Fatalf("missing query to %s in %s", target.name, path)
				}
				last := records[len(records)-1]
				if last.RequestID != result.RequestID || last.Result != "ok" || last.SampledAt == nil || !last.SampledAt.Equal(result.SampledAt) {
					t.Fatalf("query to %s did not match %s", target.name, path)
				}
			}
		}
	})
}

func get(t *testing.T, client *http.Client, url, token string, status int, body any) {
	t.Helper()
	request, err := http.NewRequest(http.MethodGet, url, nil)
	if err != nil {
		t.Fatal(err)
	}
	if token != "" {
		request.Header.Set("Authorization", "Bearer "+token)
	}
	response, err := client.Do(request)
	if err != nil {
		t.Fatal(err)
	}
	defer response.Body.Close()
	if response.StatusCode != status {
		t.Fatalf("GET %s = %d, want %d", url, response.StatusCode, status)
	}
	if err := json.NewDecoder(response.Body).Decode(body); err != nil {
		t.Fatal(err)
	}
}

func events(t *testing.T, path string) []event {
	t.Helper()
	file, err := os.Open(path)
	if err != nil {
		t.Fatal(err)
	}
	defer file.Close()
	var records []event
	lines := bufio.NewScanner(file)
	for lines.Scan() {
		var entry event
		if err := json.Unmarshal(lines.Bytes(), &entry); err != nil {
			t.Fatal(err)
		}
		records = append(records, entry)
	}
	if err := lines.Err(); err != nil {
		t.Fatal(err)
	}
	return records
}
