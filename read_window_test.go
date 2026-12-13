package main

import (
	"context"
	"crypto/ed25519"
	"crypto/rand"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"path/filepath"
	"strings"
	"sync/atomic"
	"testing"
	"time"
)

// Replay A losing the only contact while C still holds its last confirmation.
// A retry, a controller restart and an unacknowledged withdrawal must preserve
// the last receipt without assigning its success to a newer request.
func TestConfirmationOutageAndRecovery(t *testing.T) {
	var offline atomic.Bool
	target := httptest.NewTLSServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if offline.Load() {
			panic(http.ErrAbortHandler)
		}
		var signed signedWindow
		if r.Method != "POST" || r.URL.Path != "/v1/read-windows" || json.NewDecoder(r.Body).Decode(&signed) != nil {
			t.Error("expected scoped confirmation")
			w.WriteHeader(http.StatusBadRequest)
			return
		}
		respond(w, 200, map[string]any{"request_id": r.Header.Get(requestIDHeader), "grant": signed.Grant, "read_until_unix": signed.Grant.Expires})
	}))
	defer target.Close()
	_, key, err := ed25519.GenerateKey(rand.Reader)
	if err != nil {
		t.Fatal(err)
	}
	scope := windowScope{Node: "C", Source: "B", Agent: "observer", Version: 2, ReadHostname: true, ReadResources: true}
	plan := windowPlan{windowScope: scope}
	sender := controller{source: "A", nodes: map[string]upstream{
		"B": {},
		"C": {url: target.URL + "/v1/hostname", client: target.Client(), token: strings.Repeat("1", 64)},
	}, windows: []windowPlan{plan}, signWindow: windowSigner(key)}
	path := filepath.Join(t.TempDir(), "a.jsonl")
	open := func() {
		t.Helper()
		sender.audit, err = openJournal(path)
		if err != nil {
			t.Fatal(err)
		}
		log := sender.audit
		t.Cleanup(func() { log.Close() })
	}
	open()
	// Start from a real persisted receipt whose expiry is earlier than a fresh one.
	start := time.Now().Unix() - 3600
	first := windowReport{Scope: scope, Result: "ok", ConfirmedAt: start, ConfirmedID: strings.Repeat("7", 32), ReadUntil: start + 604800}
	first.AttemptAt, first.AttemptID = start, first.ConfirmedID
	if err := sender.audit.record(&event{Action: "read_window", RequestID: first.AttemptID, Window: &first}); err != nil {
		t.Fatal(err)
	}
	evidence := func() windowReport {
		t.Helper()
		rows := sender.windowReports("C")
		if len(rows) != 1 || rows[0].Scope != scope {
			t.Fatalf("missing or foreign receipt: %+v", rows)
		}
		return rows[0]
	}
	send := func(ok bool) windowReport {
		t.Helper()
		before := evidence()
		if sender.sendWindow(context.Background(), sender.windows[0]) != ok {
			t.Fatalf("confirmation success should be %v", ok)
		}
		current := evidence()
		if current.AttemptID == before.AttemptID || current.AttemptID == "" {
			t.Fatal("attempt ID reused")
		}
		if ok {
			if current.ConfirmedID != current.AttemptID || current.Result != "ok" {
				t.Fatal("missing matching receipt")
			}
		} else if current.ConfirmedID != before.ConfirmedID || current.ConfirmedAt != before.ConfirmedAt || current.ReadUntil != before.ReadUntil || current.Result != "unreachable" {
			t.Fatalf("failed confirmation changed evidence: %+v", current)
		}
		return current
	}
	offline.Store(true)
	failed := send(false)
	if err := sender.audit.Close(); err != nil {
		t.Fatal(err)
	}
	open()
	if evidence() != failed {
		t.Fatal("last attempt or previous confirmation lost on restart")
	}
	send(false)
	offline.Store(false)
	renewed := send(true)
	if renewed.ReadUntil != renewed.ConfirmedAt+604800 || renewed.ReadUntil <= first.ReadUntil {
		t.Fatal("missing new bounded confirmation")
	}
	sender.windows[0].Withdraw = true
	if r := evidence(); !r.Withdraw || r.Result != "pending" || r.ConfirmedID != renewed.ConfirmedID {
		t.Fatalf("premature withdrawal: %+v", r)
	}
	offline.Store(true)
	pending := send(false)
	if !pending.Withdraw || pending.ReadUntil != renewed.ReadUntil {
		t.Fatal("lost pending withdrawal")
	}
	offline.Store(false)
	withdrawn := send(true)
	if !withdrawn.Withdraw || withdrawn.ReadUntil != 0 {
		t.Fatal("withdrawal not acknowledged")
	}
	if n := len(events(t, path)); n != 6 {
		t.Fatalf("expected six receipts, got %d", n)
	}
}
