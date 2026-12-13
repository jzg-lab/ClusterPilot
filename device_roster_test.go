package main

import (
	"context"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

func TestRosterInputAndRecipients(t *testing.T) {
	dir := t.TempDir()
	file := filepath.Join(dir, "signed")
	c := controller{source: "A", nodes: map[string]upstream{"B": {token: "client"}, "C": {token: "client"}, "X": {}}}
	for _, ids := range [][]string{{}, {"A"}, {"B", "B"}, {"Y"}, {"X"}, {"C", "A"}} {
		if c.prepareRoster(&rosterConfig{file, ids}) == nil {
			t.Fatal("unexpected roster audience", ids)
		}
	}
	if c.prepareRoster(&rosterConfig{"relative", []string{"B"}}) == nil {
		t.Fatal("relative path")
	}
	if c.prepareRoster(&rosterConfig{file, []string{"C", "B"}}) != nil {
		t.Fatal("valid audience")
	}
	c.source = "B"
	if c.prepareRoster(&rosterConfig{file, []string{"C"}}) == nil {
		t.Fatal("caller became issuer")
	}
	write := func(data string) {
		t.Helper()
		if err := os.WriteFile(file, []byte(data), 0600); err != nil {
			t.Fatal(err)
		}
	}
	envelope := func(ver, start, end int) string {
		return fmt.Sprintf(`{"signature":"test","body":{"roster":{"version":%d,"issued_unix":%d,"expires_unix":%d}}}`, ver, start, end)
	}
	reject := func(f string) {
		t.Helper()
		if _, _, err := readRoster(f, "C", 100); err == nil {
			t.Fatal("unexpected acceptance")
		}
	}
	for _, bad := range []string{strings.Repeat("x", 65537), "{}", envelope(0, 99, 200), envelope(1, 101, 200), envelope(1, 1, 100), envelope(1, 1, 604802)} {
		write(bad)
		reject(file)
	}
	valid := envelope(2, 99, 604899)
	write(valid)
	data, want, err := readRoster(file, "C", 100)
	if err != nil || string(data) != valid || want.Version != 2 || len(want.SHA256) != 64 || want.Node != "C" {
		t.Fatal("valid file")
	}
	if err := os.Symlink(file, file+".link"); err != nil {
		t.Fatal(err)
	}
	reject(file + ".link")
	if err := os.Chmod(file, 0660); err != nil {
		t.Fatal(err)
	}
	reject(file)
}

func TestRosterDeliveryAndRecovery(t *testing.T) {
	want := rosterReceipt{"C", 2, time.Now().Unix() + 600, strings.Repeat("f", 64)}
	cases := []string{"ok", "hash", "node", "version", "expiry", "id", "error", "status", "length", "stop"}
	for _, name := range cases {
		t.Run(name, func(t *testing.T) {
			srv := httptest.NewTLSServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
				id := r.Header.Get(requestIDHeader)
				payload, err := io.ReadAll(r.Body)
				if len(id) != 32 || err != nil || string(payload) != "signed" || r.Method != "POST" || r.URL.Path != "/v1/device-roster" || r.Header.Get(deadlineHeader) == "" || r.Header.Get("Authorization") != "Bearer client" {
					t.Error("unexpected request")
				}
				receipt := want
				code := 200
				reason := ""
				switch name {
				case "hash":
					receipt.SHA256 = strings.Repeat("e", 64)
				case "node":
					receipt.Node = "B"
				case "version":
					receipt.Version--
				case "expiry":
					receipt.Expires--
				case "id":
					id = "different"
				case "error":
					reason = "roster_unconfirmed"
				case "status":
					code = 409
				case "length":
					reason = strings.Repeat("x", 4096)
				case "stop":
					t.Error("sent before admission")
				}
				w.WriteHeader(code)
				_ = json.NewEncoder(w).Encode(map[string]any{"request_id": id, "roster": receipt, "error": reason})
			}))
			defer srv.Close()
			path := filepath.Join(t.TempDir(), "audit")
			log, err := openJournal(path)
			if err != nil {
				t.Fatal(err)
			}
			n := upstream{url: srv.URL + "/v1/hostname", token: "client", client: srv.Client()}
			if name == "stop" {
				n.membershipFile = path + ".missing"
			}
			c := controller{nodes: map[string]upstream{"C": n}, source: "A", audit: log}
			if c.deliverRoster(context.Background(), []byte("signed"), want) != (name == "ok") {
				t.Fatal("wrong receipt decision")
			}
			if err := log.Close(); err != nil {
				t.Fatal(err)
			}
			again, err := openJournal(path)
			if err != nil {
				t.Fatal(err)
			}
			defer again.Close()
			data, err := os.ReadFile(path)
			var ev event
			expected := "unconfirmed"
			if name == "ok" {
				expected = "ok"
			} else if name == "stop" {
				expected = "membership_unavailable"
			}
			if err != nil || json.Unmarshal(data, &ev) != nil || ev.Result != expected || len(ev.RequestID) != 32 || ev.Roster == nil || *ev.Roster != want || ev.Action != "device_roster" || len(again.windows) != 0 || len(again.last) != 0 || strings.Contains(string(data), "Bearer") {
				t.Fatal("receipt lost, duplicated or mixed with read authorization")
			}
		})
	}
}
