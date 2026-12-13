package main

import (
	"context"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func TestExecutorGrants(t *testing.T) {
	token := strings.Repeat("c", 64)
	log, err := openJournal(filepath.Join(t.TempDir(), "executor.jsonl"))
	if err != nil {
		t.Fatal(err)
	}
	defer log.Close()
	handler := executorConfig{Agent: "management", BootstrapNodes: []string{"C"}}.handler(token, log)
	for _, tc := range []struct {
		node, credential, result string
		status                   int
	}{
		{"B", "", "unauthenticated", 401},
		{"B", token, "forbidden", 403},
		{"C", token, "bootstrap_unavailable", 501},
	} {
		req := httptest.NewRequest(http.MethodPost, "/v1/nodes/"+tc.node+"/bootstrap", nil)
		req.Header.Set("Authorization", "Bearer "+tc.credential)
		res := httptest.NewRecorder()
		handler.ServeHTTP(res, req)
		var body failure
		if err := json.Unmarshal(res.Body.Bytes(), &body); err != nil {
			t.Fatal(err)
		}
		if res.Code != tc.status || body.Error != tc.result || body.Node != tc.node || !isHex(body.RequestID, 16) {
			t.Fatalf("bootstrap %s: %d %+v", tc.node, res.Code, body)
		}
		records := events(t, log.Name())
		last := records[len(records)-1]
		if last.RequestID != body.RequestID || last.Action != "bootstrap" || last.Node != tc.node ||
			last.Result != tc.result || (last.Agent == "management") != (tc.credential == token) {
			t.Fatalf("unexpected audit entry: %+v", last)
		}
	}
	req := httptest.NewRequest(http.MethodPost, "/v1/nodes/B/bootstrap", strings.NewReader("secret"))
	res := httptest.NewRecorder()
	handler.ServeHTTP(res, req)
	data, err := os.ReadFile(log.Name())
	if err != nil || res.Code != 400 || strings.Contains(string(data), "secret") || strings.Contains(string(data), token) {
		t.Fatal("expected invalid body rejection and credential-free audit")
	}
}

func TestVerifiedMembership(t *testing.T) {
	dir := t.TempDir()
	trust := filepath.Join(dir, "known_hosts")
	if err := os.WriteFile(trust, []byte("operator-approved key\n"), 0600); err != nil {
		t.Fatal(err)
	}
	keys, err := os.ReadFile(trust)
	if err != nil {
		t.Fatal(err)
	}
	sum := sha256.Sum256(keys)
	path := filepath.Join(dir, "C")
	n := upstream{membershipFile: path}
	if n.joined("C") {
		t.Fatal("candidate listed before verification")
	}
	member := membership{"C", "test-host", hex.EncodeToString(sum[:]), strings.Repeat("1", 32)}
	if err := saveMember(path, member); err != nil {
		t.Fatal(err)
	}
	if !n.joined("C") || n.joined("D") {
		t.Fatal("membership not bound to correct node")
	}
	if err := saveMember(path, member); !errors.Is(err, os.ErrExist) {
		t.Fatal("existing record replaced", err)
	}
	entry := event{Node: "C"}
	target := bootstrapTarget{KnownHostsFile: trust, MembershipFile: path}
	if result, status := target.enroll(context.Background(), &entry); result != "already_joined" || status != 200 || entry.Hostname != member.Hostname {
		t.Fatal("duplicate attempted another installation")
	}
	if err := os.WriteFile(trust, []byte("different key\n"), 0600); err != nil {
		t.Fatal(err)
	}
	if result, status := target.enroll(context.Background(), &entry); result != "host_identity_error" || status != 409 {
		t.Fatal("changed host identity reused a membership")
	}
}

func TestPrivateVerificationRejectsFallback(t *testing.T) {
	target := bootstrapTarget{PrivateName: "127.0.0.1", PrivateIP: "10.0.0.3"}
	if _, err := target.privateAddress(context.Background()); err == nil {
		t.Fatal("foreign address accepted for the private SSH check")
	}
	target.PrivateName = "10.0.0.3"
	if ip, err := target.privateAddress(context.Background()); err != nil || ip != target.PrivateIP {
		t.Fatal(ip, err)
	}
}
