package main

import (
	"net/http"
	"slices"
	"time"
)

const projectHistoryLimit = 12

// Only copies of the authenticated subject's own observations can be returned.
// No filesystem paths, credentials, or other journal fields are exposed.
type projectRecord struct {
	RequestID string           `json:"request_id"`
	At        time.Time        `json:"at"`
	Result    string           `json:"result"`
	SampledAt *time.Time       `json:"sampled_at,omitempty"`
	Revision  *projectRevision `json:"revision,omitempty"`
	Change    string           `json:"change,omitempty"`
	Previous  string           `json:"previous_request_id,omitempty"`
}

type projectHistory struct {
	LastSuccess *projectRecord  `json:"last_success,omitempty"`
	Rows        []projectRecord `json:"rows"`
}

func compareRevision(before, after projectRevision) string {
	branchChanged := (before.Branch == nil) != (after.Branch == nil) || before.Branch != nil && *before.Branch != *after.Branch
	if before.Commit != after.Commit {
		if branchChanged {
			return "both_changed"
		}
		return "commit_changed"
	}
	if branchChanged {
		return "branch_changed"
	}
	return "unchanged"
}

func (j *journal) rememberProject(key historyKey, e event) {
	if !validID(e.Project) || !validID(e.Node) || !validID(e.Agent) || !isHex(e.RequestID, 16) || e.At.IsZero() {
		return
	}
	switch e.Result {
	case "forbidden", "service_identity_error":
		// A known refusal invalidates older history for this copy, including on replay.
		delete(j.last, key)
		delete(j.projects, key)
		return
	case "ok":
		if e.Revision == nil || !e.Revision.valid() || e.SampledAt == nil || e.SampledAt.IsZero() {
			return
		}
	case "project_changing", "project_unavailable", "project_access_denied", "project_unsupported",
		"unreachable", "node_error", "request_expired", "node_identity_error", "clock_uncertain":
	default:
		return
	}
	if j.projects == nil {
		j.projects = make(map[historyKey]*projectHistory)
	}
	h := j.projects[key]
	if h == nil {
		h = &projectHistory{}
		j.projects[key] = h
	}
	r := projectRecord{RequestID: e.RequestID, At: e.At, Result: e.Result}
	if e.Result == "ok" {
		r.Revision = e.Revision
		r.SampledAt = e.SampledAt
		// Concurrent requests can complete in reverse order. Never replace a newer sample
		// with an earlier one or claim a rollback based on an out-of-order response.
		if prev := h.LastSuccess; prev != nil && !e.SampledAt.After(*prev.SampledAt) {
			r.Change = "out_of_order"
		} else {
			if prev := h.LastSuccess; prev != nil {
				r.Change = compareRevision(*prev.Revision, *e.Revision)
				r.Previous = prev.RequestID
			} else {
				r.Change = "first"
			}
			h.LastSuccess = &r
			j.last[key] = *e.SampledAt
		}
	}
	h.Rows = append(h.Rows, r)
	if len(h.Rows) > projectHistoryLimit {
		h.Rows = h.Rows[1:]
	}
}

func (c controller) projectHistory(w http.ResponseWriter, r *http.Request) {
	name, _ := c.identify(r)
	if name == "" {
		respond(w, 401, failure{Error: "unauthenticated"})
		return
	}
	node, id := r.PathValue("node"), r.PathValue("project")
	if !validID(node) || !validID(id) || r.Method != http.MethodGet || r.URL.RawQuery != "" {
		respond(w, 400, failure{Error: "invalid_project_request"})
		return
	}
	if !slices.Contains(c.agents[name].projectNodes[id], node) || !c.nodes[node].joined(node) {
		respond(w, 403, failure{Error: "forbidden"})
		return
	}
	k := event{Source: c.source, Agent: name, Node: node, Project: id, Action: projectAction}
	history := projectHistory{Rows: []projectRecord{}}
	c.audit.mu.Lock()
	if current := c.audit.projects[k.historyKey()]; current != nil {
		history.Rows = slices.Clone(current.Rows)
		history.LastSuccess = current.LastSuccess
	}
	c.audit.mu.Unlock()
	slices.Reverse(history.Rows)
	respond(w, 200, struct {
		Source  string `json:"source"`
		Agent   string `json:"agent"`
		Project string `json:"project"`
		Node    string `json:"node"`
		projectHistory
	}{c.source, name, id, node, history})
}
