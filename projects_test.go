package main

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

func TestProjectResponse(t *testing.T) {
	id := strings.Repeat("1", 32)
	hash := strings.Repeat("a", 40)
	now := time.Now().UTC()
	for _, tc := range []struct {
		reason   string
		revision map[string]any
		want     int
	}{
		{"branch", map[string]any{"branch": "main", "commit": hash}, 200},
		{"unicode", map[string]any{"branch": "release/文档", "commit": hash}, 200},
		{"detached", map[string]any{"branch": nil, "commit": strings.Repeat("a", 64)}, 200},
		{"missing", map[string]any{"commit": hash}, 502},
		{"empty", map[string]any{"branch": "", "commit": hash}, 502},
		{"hidden", map[string]any{"branch": "feature/.hidden", "commit": hash}, 502},
		{"bidi", map[string]any{"branch": "feat/\u202eabcd", "commit": hash}, 502},
		{"hash", map[string]any{"branch": "main", "commit": strings.Repeat("a", 41)}, 502},
		{"unborn", map[string]any{"branch": nil, "commit": strings.Repeat("0", 40)}, 502},
		{"object", map[string]any{"branch": map[string]string{}, "commit": hash}, 502},
	} {
		t.Run(tc.reason, func(t *testing.T) {
			eventForRequest := func() event { return event{RequestID: id, Node: "Mac", Project: "Work", Result: "node_error"} }
			payload := map[string]any{"project": "Work", "node": "Mac", "request_id": id, "sampled_at": now, "revision": tc.revision}
			check := func(want int) {
				t.Helper()
				e := eventForRequest()
				data, err := json.Marshal(payload)
				if err != nil {
					t.Fatal(err)
				}
				if got := projectResponse(data, 200, &e); got != want || (want == 200) != (e.Revision != nil && e.SampledAt != nil && e.Result == "ok") {
					t.Fatalf("status %d entry %+v", got, e)
				}
			}
			check(tc.want)
			for k, v := range map[string]any{"project": "Other", "node": "C", "request_id": "stale", "sampled_at": now.Add(-3 * time.Minute), "revision": nil} {
				prior := payload[k]
				payload[k] = v
				check(502)
				payload[k] = prior
			}
			payload["sampled_at"] = now.Add(time.Hour)
			check(502)
		})
	}
}

func TestProjectDirectoryAndChoice(t *testing.T) {
	journal, err := openJournal(filepath.Join(t.TempDir(), "events"))
	if err != nil {
		t.Fatal(err)
	}
	defer journal.Close()
	m, other, owner := strings.Repeat("a", 64), strings.Repeat("b", 64), strings.Repeat("c", 64)
	c := controller{source: "A", audit: journal, inventoryToken: owner, nodes: map[string]upstream{
		"C": {url: "https://c.invalid"}, "Mac": {url: "https://mac.invalid"},
		"Gone": {url: "https://gone.invalid", membershipFile: filepath.Join(t.TempDir(), "absent")},
	}, agents: map[string]agent{
		"management": {token: m, projectNodes: map[string][]string{"App": {"C", "Mac"}, "Old": {"Gone"}, "Demo": {"C"}}},
		"other":      {token: other, projectNodes: map[string][]string{"Private": {"C"}}},
	}}
	srv := httptest.NewServer(c.handler())
	defer srv.Close()
	read := func(path, token string, status int, result any) {
		t.Helper()
		get(t, srv.Client(), srv.URL+"/v1/"+path, token, status, result)
	}
	var listing struct{ Projects []projectLocation }
	read("projects", "", 401, &failure{})
	read("projects", other, 200, &listing)
	if len(listing.Projects) != 1 || listing.Projects[0].Project != "Private" {
		t.Fatal(listing)
	}
	read("projects", m, 200, &listing)
	if p := listing.Projects; len(p) != 3 || p[0].Node != "C" || p[1].Node != "Mac" || p[2].Project != "Demo" {
		t.Fatal(listing)
	}
	var refused failure
	read("projects/App/revision", m, http.StatusConflict, &refused)
	if refused.Error != "project_node_required" || !isHex(refused.RequestID, 16) {
		t.Fatal(refused)
	}
	read("nodes/Gone/projects/Old/revision", m, 403, &failure{})
	read("projects/Private/revision", m, 403, &failure{})
	read("projects/App/revision?path=x", m, 400, &failure{})
	read("projects/App/revision", other, 403, &failure{})
	read("projects/App/revision", "", 401, &failure{})
	read("projects?node=C", m, 400, &failure{})
	var inventory []struct {
		ID       string
		Projects []projectLocation
	}
	read("inventory", owner, 200, &inventory)
	if len(inventory) != 2 || len(inventory[0].Projects) != 2 || len(inventory[1].Projects) != 1 {
		t.Fatal(inventory)
	}
	for _, d := range inventory {
		for _, p := range d.Projects {
			if p.Project == "Private" || p.Node != d.ID {
				t.Fatal(p)
			}
		}
	}
}

func TestBoundedProjectHistory(t *testing.T) {
	path := filepath.Join(t.TempDir(), "history")
	j, err := openJournal(path)
	if err != nil {
		t.Fatal(err)
	}
	stamp := time.Now().UTC()
	b := "main"
	e := event{Action: projectAction, Agent: "owner", Source: "A", Node: "Mac", Project: "App", Result: "ok", RequestID: strings.Repeat("b", 32), Revision: &projectRevision{Branch: &b, Commit: strings.Repeat("1", 40)}, SampledAt: &stamp}
	if err := j.record(&e); err != nil {
		t.Fatal(err)
	}
	old := stamp.Add(-time.Minute)
	e.SampledAt = &old
	e.RequestID = strings.Repeat("c", 32)
	e.Revision = &projectRevision{Commit: strings.Repeat("2", 40)}
	if err := j.record(&e); err != nil {
		t.Fatal(err)
	}
	if j.projects[e.historyKey()].Rows[1].Change != "out_of_order" {
		t.Fatal("late response changed current revision")
	}
	e.Result = "unreachable"
	e.SampledAt = nil
	e.Revision = nil
	for i := 0; i < 22; i++ {
		e.RequestID = strings.Repeat("a", 30) + string("0123456789abcdef"[i/16]) + string("0123456789abcdef"[i%16])
		if err := j.record(&e); err != nil {
			t.Fatal(err)
		}
	}
	j.Close()
	j, err = openJournal(path)
	if err != nil {
		t.Fatal(err)
	}
	defer j.Close()
	h := j.projects[e.historyKey()]
	if len(h.Rows) != projectHistoryLimit || h.LastSuccess.RequestID != strings.Repeat("b", 32) || h.Rows[len(h.Rows)-1].RequestID != e.RequestID {
		t.Fatal("retention")
	}
	if compareRevision(*h.LastSuccess.Revision, projectRevision{Commit: strings.Repeat("1", 40)}) != "branch_changed" || compareRevision(*h.LastSuccess.Revision, projectRevision{Branch: &b, Commit: strings.Repeat("2", 40)}) != "commit_changed" {
		t.Fatal("incorrect comparison")
	}
}
