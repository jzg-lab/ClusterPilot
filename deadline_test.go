package main

import (
	"context"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"path/filepath"
	"strconv"
	"strings"
	"testing"
	"time"
)

// Only an explicit refusal matching this request can prove that the target
// rejected a late read. Transport failures by themselves never prove this.
func TestBoundedReadReply(t *testing.T) {
	id := strings.Repeat("a", 32)
	other := strings.Repeat("b", 32)
	for _, tt := range []struct {
		name                  string
		status                int
		reason, replyID       string
		wantStatus            int
		wantResult, wantPhase string
	}{
		{"expired", 408, "request_expired", id, 504, "request_expired", "before_execution"},
		{"other request", 408, "request_expired", other, 502, "node_error", ""},
		{"missing id", 408, "request_expired", "", 502, "node_error", ""},
		{"unexpected reason", 408, "upstream_timeout", id, 502, "node_error", ""},
		{"unexpected status", 400, "request_expired", id, 502, "node_error", ""},
		{"malformed deadline", 400, "invalid_deadline", id, 502, "node_error", "invalid_deadline"},
		{"other deadline", 400, "invalid_deadline", other, 502, "node_error", ""},
		{"expired grant", 403, "read_window_expired", id, 403, "read_window_expired", "authorization"},
		{"other grant", 403, "read_window_expired", other, 403, "forbidden", ""},
		{"clock", 503, "clock_uncertain", id, 503, "clock_uncertain", "authorization"},
		{"other clock", 503, "clock_uncertain", other, 502, "node_error", ""},
	} {
		t.Run(tt.name, func(t *testing.T) {
			// A shorter caller budget must survive the proxy trip unchanged.
			deadline := time.Now().Add(4 * time.Second)
			server := httptest.NewTLSServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
				if r.Header.Get(requestIDHeader) != id || r.Header.Get(deadlineHeader) != strconv.FormatInt(deadline.UnixMilli(), 10) {
					t.Error("caller deadline or request id changed")
				}
				respond(w, tt.status, failure{Error: tt.reason, RequestID: tt.replyID})
			}))
			defer server.Close()
			node := upstream{url: server.URL + "/v1/hostname", token: strings.Repeat("1", 64), client: server.Client()}
			ctx, cancel := context.WithDeadline(context.Background(), deadline)
			defer cancel()
			request := httptest.NewRequest(http.MethodGet, "/", nil).WithContext(ctx)
			e := event{Action: "hostname", RequestID: id}
			got := node.query(request, &e)
			if got != tt.wantStatus || e.Result != tt.wantResult || e.FailurePhase != tt.wantPhase || e.SampledAt != nil || e.Hostname != "" || e.DeadlineMS != deadline.UnixMilli() {
				t.Fatalf("status %d, event %+v", got, e)
			}
		})
	}
}

func TestBoundedReadGoTarget(t *testing.T) {
	log, err := openJournal(filepath.Join(t.TempDir(), "node.jsonl"))
	if err != nil {
		t.Fatal(err)
	}
	defer log.Close()
	token := strings.Repeat("1", 64)
	handler := nodeHandler(token, log)
	expired := time.Now().Add(-time.Second).UnixMilli()
	valid := time.Now().Add(time.Minute).UnixMilli()
	stamp := strconv.FormatInt(valid, 10)
	for i, tt := range []struct {
		name     string
		headers  []string
		status   int
		result   string
		deadline int64
	}{
		{"legacy", nil, 200, "ok", 0},
		{"valid", []string{stamp}, 200, "ok", valid},
		{"expired", []string{strconv.FormatInt(expired, 10)}, 408, "request_expired", expired},
		{"duplicate", []string{stamp, stamp}, 400, "invalid_deadline", 0},
		{"malformed", []string{""}, 400, "invalid_deadline", 0},
		{"too far", []string{strconv.FormatInt(valid+120000, 10)}, 400, "invalid_deadline", 0},
	} {
		t.Run(tt.name, func(t *testing.T) {
			id := strings.Repeat(strconv.Itoa(i+1), 32)
			req := httptest.NewRequest(http.MethodGet, "/v1/hostname", nil)
			req.Header.Set("Authorization", "Bearer "+token)
			req.Header.Set(requestIDHeader, id)
			for _, value := range tt.headers {
				req.Header.Add(deadlineHeader, value)
			}
			res := httptest.NewRecorder()
			handler.ServeHTTP(res, req)
			var reply struct {
				sample
				Error string
			}
			if err := json.Unmarshal(res.Body.Bytes(), &reply); err != nil {
				t.Fatal(err)
			}
			rows := events(t, log.Name())
			if len(rows) != i+1 {
				t.Fatalf("got %d records for %d attempts", len(rows), i+1)
			}
			row := rows[i]
			if res.Code != tt.status || row.Result != tt.result || row.DeadlineMS != tt.deadline || reply.RequestID != id || row.RequestID != id {
				t.Fatalf("bad status or audit: %d %+v", res.Code, row)
			}
			if tt.status == 200 {
				if row.SampledAt == nil || row.Hostname == "" || reply.Hostname != row.Hostname || !reply.SampledAt.Equal(*row.SampledAt) {
					t.Error("missing sample")
				}
			} else if reply.Error != tt.result || row.Hostname != "" || row.SampledAt != nil || reply.Hostname != "" || !reply.SampledAt.IsZero() {
				t.Error("refused read produced a sample or lost the refusal reason")
			}
		})
	}
}
