package main

import (
	"net/http"
	"net/http/httptest"
	"net/url"
	"strings"
	"testing"
	"time"
)

func TestCapacityEligibility(t *testing.T) {
	now := time.Now().UTC()
	available := capacity{OS: "linux", Arch: "x86_64", CPUThreads: 4, MemoryTotal: 2 << 30, MemoryAvailable: 1 << 30, DiskTotal: 15 << 30, DiskAvailable: 3 << 30}
	sample := event{At: now, SampledAt: &now, Result: "ok", Resources: &available}
	for _, test := range []struct{ raw, reason string }{
		{"", "fits"}, {"cpu_threads=4&disk_mib=3072&memory_mib=1024", "fits"},
		{"cpu_threads=5", "cpu"}, {"os=macos", "os"}, {"arch=aarch64", "arch"},
		{"memory_mib=1025", "memory"}, {"disk_mib=4096", "disk"},
	} {
		q, err := url.ParseQuery(test.raw)
		if err != nil {
			t.Fatal(err)
		}
		spec, ok := parseRequirements(q)
		if !ok {
			t.Fatal(test.raw)
		}
		if got := spec.assess("C", sample, now); got.Reason != test.reason {
			t.Fatal(test.raw, got)
		}
	}
	for _, raw := range []string{"disk_mib=-1", "arch=invalid/address", "gpu=1", "cpu_threads=4&cpu_threads=8", "memory_mib=4294967296"} {
		q, _ := url.ParseQuery(raw)
		if _, ok := parseRequirements(q); ok {
			t.Fatal("invalid input accepted", raw)
		}
	}
	spec := requirements{}
	for _, timeShift := range []time.Duration{sampleLifetime, -11 * time.Second} {
		at := now.Add(-timeShift)
		old := sample
		old.SampledAt = &at
		if got := spec.assess("C", old, now); got.Reason != "stale" || got.Resources != nil {
			t.Fatal(got)
		}
	}
	sample.Result = "forbidden"
	if result := spec.assess("C", sample, now); result.Resources != nil || result.Reason != "forbidden" {
		t.Fatal(result)
	}
}

func TestCapacityNeverCrossesAgents(t *testing.T) {
	audit, err := openJournal(t.TempDir() + "/audit.jsonl")
	if err != nil {
		t.Fatal(err)
	}
	defer audit.Close()
	now := time.Now().UTC()
	sample := event{Source: "A", Node: "C", Agent: "management", Action: "resources", Result: "ok", RequestID: strings.Repeat("a", 32), SampledAt: &now,
		Resources: &capacity{OS: "linux", Arch: "x86_64", CPUThreads: 1, MemoryTotal: 1, DiskTotal: 1}}
	if err := audit.record(&sample); err != nil {
		t.Fatal(err)
	}
	guest := agent{token: "guest-token", nodes: []string{"C"}, resourceNodes: []string{"C"}}
	control := controller{source: "A", agents: map[string]agent{"guest": guest}, nodes: map[string]upstream{"C": {}}, audit: audit}
	for _, token := range []string{"guest-token", "other"} {
		req := httptest.NewRequest("GET", "/v1/candidates", nil)
		req.Header.Set("Authorization", "Bearer "+token)
		w := httptest.NewRecorder()
		control.handler().ServeHTTP(w, req)
		if token == "guest-token" && !strings.Contains(w.Body.String(), "not_sampled") {
			t.Fatal(w.Body.String())
		}
		if token == "other" && w.Code != http.StatusUnauthorized {
			t.Fatal(w.Code)
		}
		if strings.Contains(w.Body.String(), "x86_64") || strings.Contains(w.Body.String(), sample.RequestID) {
			t.Fatal("wrong subject")
		}
	}
}
