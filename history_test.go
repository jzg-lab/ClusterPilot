package main

import (
	"context"
	"crypto/tls"
	"errors"
	"io"
	"net"
	"net/url"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

func TestPeerCannotUseLegacyIdentity(t *testing.T) {
	cfg := controllerConfig{Source: "B", Nodes: map[string]nodeConfig{"C": {TokenFile: "unused"}}}
	if _, err := cfg.handler(nil); err == nil || !strings.Contains(err.Error(), "per-agent identities") {
		t.Fatalf("legacy identity on non-management source: %v", err)
	}
}

func TestLastSuccessIsScopedAfterRestart(t *testing.T) {
	path := filepath.Join(t.TempDir(), "queries.jsonl")
	open := func() *journal {
		j, err := openJournal(path)
		if err != nil {
			t.Fatal(err)
		}
		return j
	}
	j := open()
	at := time.Now().UTC()
	if err := j.record(&event{Source: "B", Node: "C", Agent: "build", Action: "hostname", Result: "ok", SampledAt: &at}); err != nil {
		t.Fatal(err)
	}
	legacy := at.Add(-time.Minute)
	if err := j.record(&event{Node: "C", Agent: "management", Result: "ok", SampledAt: &legacy}); err != nil {
		t.Fatal(err)
	}
	if err := j.Close(); err != nil {
		t.Fatal(err)
	}
	j = open()
	defer j.Close()
	for _, tt := range []struct {
		source, agent, target, action string
		want                          *time.Time
	}{
		{"B", "build", "C", "hostname", &at},
		{"A", "management", "C", "hostname", &legacy},
		{"A", "build", "C", "hostname", nil},
		{"B", "build", "D", "hostname", nil},
		{"B", "qa", "C", "hostname", nil},
		{"B", "build", "C", "other", nil},
		{"B", "", "C", "hostname", nil},
	} {
		e := event{Source: tt.source, Agent: tt.agent, Node: tt.target, Action: tt.action, Result: "unreachable"}
		if err := j.record(&e); err != nil {
			t.Fatal(err)
		}
		if (e.LastSuccess == nil) != (tt.want == nil) || tt.want != nil && !e.LastSuccess.Equal(*tt.want) {
			t.Errorf("%+v: got %v", tt, e.LastSuccess)
		}
	}
}

func TestTransportFailurePreservesAPIResult(t *testing.T) {
	for _, tt := range []struct {
		err           error
		result, phase string
	}{
		{&tls.CertificateVerificationError{Err: errors.New("test certificate")}, "node_identity_error", "tls_identity"},
		{&net.DNSError{Err: "no such host", Name: "c.invalid"}, "unreachable", "name_resolution"},
		{context.DeadlineExceeded, "unreachable", "transport_timeout"},
		{io.EOF, "unreachable", "transport"},
	} {
		err := &url.Error{Op: "Get", URL: "https://c.invalid", Err: tt.err}
		result, phase := transportFailure(err)
		if result != tt.result || phase != tt.phase {
			t.Errorf("%v: got %s/%s, want %s/%s", err, result, phase, tt.result, tt.phase)
		}
	}
}
