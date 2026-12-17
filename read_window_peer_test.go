//go:build peer

package main

import (
	"context"
	"crypto/ed25519"
	"crypto/rand"
	"encoding/base64"
	"encoding/hex"
	"encoding/json"
	"net"
	"net/http"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"testing"
	"time"
)

func windowTrial(t *testing.T, controllerBin string) {
	admin, source, target := t.TempDir(), t.TempDir(), t.TempDir()
	cert, key := peerCert(t, target, "cp-window.invalid")
	addr := peerAddress(t)
	_, port, err := net.SplitHostPort(addr)
	peerCheck(t, err)
	secret := func() string {
		var data [32]byte
		_, err := rand.Read(data[:])
		peerCheck(t, err)
		return hex.EncodeToString(data[:])
	}
	a, b, observer, owner := secret(), secret(), secret(), secret()
	pub, priv, err := ed25519.GenerateKey(rand.Reader)
	peerCheck(t, err)
	tls := peerWrite(t, target, "ca.pem", cert)
	audit := filepath.Join(target, "target.jsonl")
	peer := map[string]any{"source": "B", "agent": "observer", "read_hostname": true, "read_resources": true, "token_file": peerWrite(t, target, "B", []byte(b)), "require_deadline": true, "read_window_key": base64.StdEncoding.EncodeToString(pub)}
	controllerGrant := map[string]any{"source": "A", "agent": "controller", "read_hostname": true, "token_file": peerWrite(t, target, "A", []byte(a))}
	node := map[string]any{"listen": addr, "node": "C", "version": 2, "audit_file": audit, "cert_file": tls, "key_file": key, "callers": []any{controllerGrant, peer}}
	launch := func() func() {
		return startPeer(t, "node-rs/target/debug/clusterpilot-node", "node", addr, target, node)
	}
	stop := launch()
	endpoint := nodeConfig{CAFile: tls, PrivateIP: "127.0.0.1", Endpoint: "https://cp-window.invalid:" + port, TokenFile: peerWrite(t, admin, "C", []byte(a))}
	transport, err := newUpstream(endpoint, readToken)
	peerCheck(t, err)
	cfg := controllerConfig{Listen: peerAddress(t), Source: "B", Audit: filepath.Join(source, "source.jsonl"), Agents: map[string]agentConfig{"observer": {TokenFile: peerWrite(t, source, "observer", []byte(observer)), Nodes: []string{"C"}, ResourceNodes: []string{"C"}}}, Nodes: map[string]nodeConfig{"C": {CAFile: tls, PrivateIP: endpoint.PrivateIP, Endpoint: endpoint.Endpoint, AgentTokens: map[string]string{"observer": peerWrite(t, source, "C", []byte(b))}}}}
	startPeer(t, controllerBin, "controller", cfg.Listen, source, cfg)
	client := &http.Client{Timeout: 10 * time.Second}
	check := func(action string, code int, reason string) {
		t.Helper()
		var reply struct {
			RequestID string     `json:"request_id"`
			Error     string     `json:"error"`
			Hostname  string     `json:"hostname"`
			Resources *capacity  `json:"resources"`
			Sampled   *time.Time `json:"sampled_at"`
		}
		get(t, client, "http://"+cfg.Listen+"/v1/nodes/C/"+action, observer, code, &reply)
		if reply.Error != reason || (code == 200) != (reply.Sampled != nil) || (code != 200 && (reply.Hostname != "" || reply.Resources != nil)) {
			t.Fatal("invalid window response", reply.Error)
		}
		var cutoff int64
		for _, path := range []string{cfg.Audit, audit} {
			found := 0
			for _, e := range events(t, path) {
				if e.RequestID != reply.RequestID {
					continue
				}
				found++
				if e.DeadlineMS == 0 || cutoff != 0 && e.DeadlineMS != cutoff || (code == 200) != (e.SampledAt != nil) || (code != 200 && (e.Result != reason || e.Hostname != "" || e.Resources != nil)) {
					t.Fatal("bad window record", e.Result)
				}
				cutoff = e.DeadlineMS
			}
			if found != 1 {
				t.Fatal("missing or duplicate record")
			}
		}
		t.Logf("B -> C %s status=%d %s request_id=%s", action, code, reason, reply.RequestID)
	}
	check("hostname", 403, "read_window_missing")
	scope := windowScope{Node: "C", Version: 2, Source: "B", Agent: "observer", ReadHostname: true, ReadResources: true}
	signing := windowSigner(priv)
	send := func(n upstream, s signedWindow, want string) {
		t.Helper()
		id := secret()[:32]
		end, status := n.sendConfirmation(context.Background(), id, s)
		if status != want || status == "ok" && end != s.Grant.Expires {
			t.Fatalf("confirmation %s want %s", status, want)
		}
	}
	now := time.Now().Unix()
	g := windowGrant{scope, now - 20, now + 4}
	bad := signing(g)
	bad.Grant.Expires++
	send(transport, bad, "invalid_read_window")
	for _, mutate := range []func(*windowGrant){
		func(w *windowGrant) { w.Version-- }, func(w *windowGrant) { w.Node = "D" }, func(w *windowGrant) { w.Agent = "other" }, func(w *windowGrant) { w.ReadResources = false },
		func(w *windowGrant) { w.Expires = w.Issued + 604801 },
	} {
		other := g
		mutate(&other)
		send(transport, signing(other), "invalid_read_window")
	}
	asB := transport
	asB.token = b
	send(asB, signing(g), "unconfirmed")
	check("hostname", 403, "read_window_missing")
	send(transport, signing(g), "ok")
	send(transport, signing(g), "ok")
	stale := g
	stale.Issued--
	send(transport, signing(stale), "read_window_conflict")
	stale.Issued = g.Issued
	stale.Expires++
	send(transport, signing(stale), "read_window_conflict")
	check("hostname", 200, "")
	stop()
	stop = launch()
	check("resources", 200, "")
	for _, test := range []struct {
		values []string
		status int
		reason string
	}{
		{nil, 400, "invalid_deadline"},
		{[]string{"not-a-clock"}, 400, "invalid_deadline"},
		{[]string{strconv.FormatInt(time.Now().Add(3*time.Minute).UnixMilli(), 10)}, 400, "invalid_deadline"},
		{[]string{"1800000000000", "1800000000000"}, 400, "invalid_deadline"},
		{[]string{strconv.FormatInt(time.Now().Add(-time.Second).UnixMilli(), 10)}, 408, "request_expired"},
	} {
		req, err := http.NewRequest(http.MethodGet, transport.url, nil)
		peerCheck(t, err)
		id := secret()[:32]
		req.Header.Set(requestIDHeader, id)
		req.Header.Set("Authorization", "Bearer "+b)
		for _, v := range test.values {
			req.Header.Add(deadlineHeader, v)
		}
		res, err := transport.client.Do(req)
		peerCheck(t, err)
		var body map[string]any
		peerCheck(t, json.NewDecoder(res.Body).Decode(&body))
		res.Body.Close()
		if res.StatusCode != test.status || body["request_id"] != id || body["error"] != test.reason || body["sampled_at"] != nil || body["hostname"] != nil {
			t.Fatalf("bad cutoff rejection %d", res.StatusCode)
		}
		rows := events(t, audit)
		last := rows[len(rows)-1]
		if last.RequestID != id || last.Result != test.reason || last.SampledAt != nil || last.Hostname != "" {
			t.Fatal("cutoff audit")
		}
	}
	time.Sleep(time.Until(time.Unix(g.Expires, 0)))
	check("hostname", 403, "read_window_expired")
	stop()
	stop = launch()
	check("resources", 403, "read_window_expired")
	send(transport, signing(g), "read_window_expired")

	// Start a real A controller, receive exactly one confirmation on C, then
	// remove A before restarting C and issuing further B requests.
	registration := endpoint
	registration.TokenFile = peerWrite(t, admin, "B", []byte(secret()))
	aa := controllerConfig{
		Listen: peerAddress(t), Audit: filepath.Join(admin, "controller.jsonl"), InventoryTokenFile: peerWrite(t, admin, "owner", []byte(owner)),
		Nodes: map[string]nodeConfig{"B": registration, "C": endpoint}, ReadWindowSeedFile: peerWrite(t, admin, "seed", []byte(hex.EncodeToString(priv.Seed()))),
		ReadWindows: []windowPlan{{windowScope: scope}},
	}
	stopA := startPeer(t, controllerBin, "controller", aa.Listen, admin, aa)
	var report windowReport
	for end := time.Now().Add(4 * time.Second); time.Now().Before(end); {
		var inventory []struct {
			ID      string         `json:"id"`
			Windows []windowReport `json:"read_windows"`
		}
		get(t, client, "http://"+aa.Listen+"/v1/inventory", owner, 200, &inventory)
		if len(inventory) == 2 && inventory[1].ID == "C" && len(inventory[1].Windows) == 1 {
			report = inventory[1].Windows[0]
			if report.Result == "ok" {
				break
			}
		}
		time.Sleep(30 * time.Millisecond)
	}
	if report.Result != "ok" || report.ReadUntil-report.ConfirmedAt != 604800 || report.Scope != scope || !isHex(report.ConfirmedID, 16) {
		t.Fatalf("missing signed confirmation %s", report.Result)
	}
	stopA()
	stop()
	stop = launch()
	check("hostname", 200, "")
	check("resources", 200, "")
	t.Logf("A stopped, target cold, confirmed for 604800 s request_id=%s", report.ConfirmedID)
	journal, err := openJournal(aa.Audit)
	peerCheck(t, err)
	if journal.windows[scope] != report {
		t.Fatal("A forgot last confirmed window")
	}
	journal.Close()
	revoke := windowGrant{scope, report.ConfirmedAt + 1, 0}
	send(transport, signing(revoke), "ok")
	check("hostname", 403, "read_window_withdrawn")
	stop()
	stop = launch()
	send(transport, signing(g), "read_window_expired")
	later := windowGrant{scope, revoke.Issued + 1, time.Now().Unix() + 400}
	send(transport, signing(later), "read_window_withdrawn")
	check("resources", 403, "read_window_withdrawn")
	stop()
	node["version"] = 3
	stop = launch()
	send(transport, signing(later), "invalid_read_window")
	check("hostname", 403, "read_window_missing")
	stop()
	state, err := os.ReadFile(audit + ".policy")
	peerCheck(t, err)
	if strings.Contains(string(state), b) || strings.Contains(string(state), a) {
		t.Fatal("credentials in policy")
	}
}
