package main

import (
	"bytes"
	"encoding/json"
	"encoding/pem"
	"fmt"
	"net/http"
	"net/http/httptest"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

func TestPairingChecksRelease(t *testing.T) {
	dir := t.TempDir()
	config := fmt.Sprintf(`{"Socket":"/unused","Pin":"%s","SHA256":"%s"}`, strings.Repeat("a", 64), strings.Repeat("0", 64))
	if err := os.WriteFile(filepath.Join(dir, "pair.json"), []byte(config), 0600); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(dir, "linux-amd64.tar.gz"), []byte("different release"), 0600); err != nil {
		t.Fatal(err)
	}
	if _, err := loadPairing(dir, "local.invalid"); err == nil {
		t.Fatal("unreviewed release")
	}
}

func TestPairingDefaultsOff(t *testing.T) {
	g := newGateway("", "")
	for path, status := range map[string]int{"/api/pairing": 401, "/pair/v1/device": 404, "/pair/v1/connect.py": 404} {
		r := httptest.NewRequest("POST", origin+path, strings.NewReader("{}"))
		r.URL.Scheme, r.URL.Host = "", ""
		r.Header.Set("Content-Type", "application/json")
		r.Header.Set("Origin", origin)
		w := httptest.NewRecorder()
		g.ServeHTTP(w, r)
		if w.Code != status {
			t.Fatalf("%s: %d", path, w.Code)
		}
	}
}

// Invoked by tests/pair_linux.py in the candidate's isolated network namespace.
func TestPairLinux(t *testing.T) {
	dir := os.Getenv("CP_PAIR_FIXTURE")
	if dir == "" {
		t.Skip("requires disposable Linux network")
	}
	g := newGateway("", "")
	server := httptest.NewTLSServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		r.Host = host
		g.ServeHTTP(w, r)
	}))
	defer server.Close()
	var err error
	g.pairing, err = loadPairing(dir, strings.TrimPrefix(server.URL, "https://"))
	if err != nil {
		t.Fatal(err)
	}
	now := time.Now()
	login, err := g.sessions.exchange(g.sessions.issue(now), "local", false, signIn{}, now)
	if err != nil {
		t.Fatal(err)
	}
	post := func(action any, token string, status int) map[string]any {
		t.Helper()
		path := "/api/pairing"
		if token != "" {
			path = "/pair/v1/device"
		}
		data, _ := json.Marshal(action)
		r := httptest.NewRequest("POST", origin+path, bytes.NewReader(data))
		r.URL.Scheme, r.URL.Host = "", ""
		r.Header.Set("Content-Type", "application/json")
		if token != "" {
			r.Header.Set("Authorization", "Bearer "+token)
		} else {
			r.Header.Set("Origin", origin)
			r.AddCookie(&http.Cookie{Name: sessionName, Value: login})
		}
		w := httptest.NewRecorder()
		g.ServeHTTP(w, r)
		var out map[string]any
		if w.Code != status || json.Unmarshal(w.Body.Bytes(), &out) != nil {
			t.Fatalf("%s status %d, want %d", path, w.Code, status)
		}
		return out
	}
	invite := map[string]string{"op": "invite", "name": "工作室"}
	issue := post(invite, "", 200)
	id := issue["pending"].(map[string]any)["id"].(string)
	post(invite, "", 409)
	post(map[string]string{"op": "cancel", "id": id}, "", 200)
	claim := map[string]string{"op": "claim", "reply_digest": strings.Repeat("2", 64)}
	post(claim, issue["code"].(string), 409)
	issue = post(invite, "", 200)
	registry := filepath.Join(dir, "state", "registry.json")
	var expired map[string]any
	raw, err := os.ReadFile(registry)
	if err != nil || json.Unmarshal(raw, &expired) != nil {
		t.Fatal("no persisted invitation")
	}
	expired["pending"].(map[string]any)["expires"] = time.Now().Unix()
	raw, _ = json.Marshal(expired)
	if err = os.WriteFile(registry, raw, 0600); err != nil {
		t.Fatal(err)
	}
	post(claim, issue["code"].(string), 409)
	issue = post(invite, "", 200)
	key := issue["code"].(string)
	cmd := issue["command"].(string)
	if strings.Contains(cmd, key) {
		t.Fatal("pairing code in argv")
	}
	home := t.TempDir()
	cert := filepath.Join(home, "ca.pem")
	if err = os.WriteFile(cert, pem.EncodeToMemory(&pem.Block{Type: "CERTIFICATE", Bytes: server.Certificate().Raw}), 0600); err != nil {
		t.Fatal(err)
	}
	pilot := filepath.Join(home, "ClusterPilot", "cpilot")
	defer func() { _ = exec.Command(pilot, "stop").Run() }()
	launch := func() *exec.Cmd {
		c := exec.Command("/bin/sh", "-c", "exec "+cmd)
		c.Env = []string{"HOME=" + home, "SSL_CERT_FILE=" + cert, "PATH=/usr/bin:/bin", "LANG=C.UTF-8"}
		c.Stdin = strings.NewReader(key + "\n")
		return c
	}
	var output bytes.Buffer
	process := launch()
	process.Stdout = &output
	process.Stderr = &output
	if err = process.Start(); err != nil {
		t.Fatal(err)
	}
	defer process.Process.Kill()
	done := make(chan error, 1)
	go func() { done <- process.Wait() }()
	read := func() map[string]any { return post(map[string]string{"op": "status"}, "", 200) }
	var review map[string]any
wait:
	for i := 0; i < 130; i++ {
		select {
		case err = <-done:
			t.Fatalf("installer exited: %v %s", err, output.String())
		case <-time.After(time.Second):
		}
		state := read()
		if state["code"] != nil || state["command"] != cmd || len(state["devices"].([]any)) != 0 {
			t.Fatal("premature registration")
		}
		review = state["pending"].(map[string]any)
		if review["phase"] == "review" {
			break wait
		}
	}
	if review["phase"] != "review" {
		t.Fatal("no signed request")
	}
	post(claim, key, 409)
	post(map[string]string{"op": "poll"}, key, 409)
	id = review["id"].(string)
	approve := map[string]string{"op": "approve", "id": id, "fingerprint": "not-the-request"}
	post(approve, "", 409)
	fp := review["fingerprint"].(string)
	before, err := os.ReadFile(filepath.Join(home, ".clusterpilot-pair", "node", "device", "application.json"))
	if err != nil || len(before) == 0 || len(fp) != 44 {
		t.Fatal("missing local request")
	}
	fmt.Println("signed application ready, rejected replay and wrong fingerprint")
	approve["fingerprint"] = fp
	// Simulate the terminal closing after the request and an operator restart
	// between membership commit and recording the reply.
	if err = process.Process.Kill(); err != nil {
		t.Fatal(err)
	}
	<-done
	original, err := os.ReadFile(registry)
	if err != nil || bytes.Contains(original, []byte(key)) {
		t.Fatal("invalid invitation storage")
	}
	post(approve, "", 200)
	post(approve, "", 409)
	interrupted := bytes.Replace(original, []byte(`"phase":"review"`), []byte(`"phase":"approving"`), 1)
	if err = os.WriteFile(registry, interrupted, 0600); err != nil {
		t.Fatal(err)
	}
	post(approve, "", 200)
	process = launch()
	process.Stdout = &output
	process.Stderr = &output
	if err = process.Start(); err != nil {
		t.Fatal(err)
	}
	defer process.Process.Kill()
	go func() { done <- process.Wait() }()
	select {
	case err = <-done:
		if err != nil || !strings.Contains(output.String(), fp) || strings.Contains(output.String(), key) {
			t.Fatalf("connect: %v %s", err, output.String())
		}
	case <-time.After(200 * time.Second):
		t.Fatal("installer timed out")
	}
	result := read()
	rows := result["devices"].([]any)
	if len(rows) != 1 || rows[0].(map[string]any)["verified"] == nil || result["pending"].(map[string]any)["phase"] != "connected" {
		t.Fatal("missing verified device")
	}
	if err = launch().Run(); err == nil {
		t.Fatal("existing installation overwritten")
	}
	after, err := os.ReadFile(filepath.Join(home, "ClusterPilot", "device", "application.json"))
	if err != nil || !bytes.Equal(before, after) {
		t.Fatal("new identity")
	}
	fmt.Println("both peers verified, existing installation preserved")
}
