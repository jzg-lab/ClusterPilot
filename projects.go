package main

import (
	"encoding/json"
	"net/http"
	"slices"
	"strings"
	"time"
	"unicode"
)

const projectAction = "project_revision"

type projectRevision struct {
	Branch *string `json:"branch"`
	Commit string  `json:"commit"`
}

// The target must explicitly report a detached HEAD as null. A missing branch
// could be a truncated/incompatible response, so never guess the checkout state.
func (v *projectRevision) UnmarshalJSON(data []byte) error {
	var wire struct {
		Branch json.RawMessage `json:"branch"`
		Commit string          `json:"commit"`
	}
	if err := json.Unmarshal(data, &wire); err != nil {
		return err
	}
	var branch *string
	if err := json.Unmarshal(wire.Branch, &branch); err != nil {
		return err
	}
	*v = projectRevision{branch, wire.Commit}
	return nil
}

func (v projectRevision) valid() bool {
	if !(isHex(v.Commit, 20) || isHex(v.Commit, 32)) || strings.Trim(v.Commit, "0") == "" || strings.ToLower(v.Commit) != v.Commit {
		return false
	}
	if v.Branch == nil {
		return true
	}
	name := *v.Branch
	if len(name) == 0 || len(name) > 240 || strings.HasSuffix(name, ".") || strings.Contains(name, "..") || strings.Contains(name, "@{") || strings.ContainsAny(name, "~^:?*[\\") {
		return false
	}
	for _, component := range strings.Split(name, "/") {
		if component == "" || strings.HasPrefix(component, ".") || strings.HasSuffix(component, ".lock") {
			return false
		}
	}
	for _, r := range name {
		if unicode.IsControl(r) || unicode.IsSpace(r) || r >= 0x202a && r <= 0x202e || r >= 0x2066 && r <= 0x2069 {
			return false
		}
	}
	return true
}

type projectSample struct {
	Project   string           `json:"project"`
	Node      string           `json:"node"`
	RequestID string           `json:"request_id"`
	SampledAt time.Time        `json:"sampled_at"`
	Revision  *projectRevision `json:"revision"`
}

func projectResponse(data []byte, code int, e *event) int {
	if code == http.StatusServiceUnavailable {
		var failure failure
		if json.Unmarshal(data, &failure) == nil && failure.RequestID == e.RequestID {
			switch failure.Error {
			case "project_unavailable", "project_changing", "project_unsupported", "project_access_denied":
				e.Result, e.FailurePhase = failure.Error, "checkout"
				return http.StatusServiceUnavailable
			case "audit_unavailable":
				e.FailurePhase = "target_audit"
			}
		}
		return http.StatusBadGateway
	}
	var sample projectSample
	if code != http.StatusOK || json.Unmarshal(data, &sample) != nil || sample.Project != e.Project ||
		sample.Node != e.Node || sample.RequestID != e.RequestID || sample.Revision == nil || !sample.Revision.valid() ||
		time.Since(sample.SampledAt) < -10*time.Second || time.Since(sample.SampledAt) >= sampleLifetime {
		return http.StatusBadGateway
	}
	e.Revision, e.SampledAt, e.Result = sample.Revision, &sample.SampledAt, "ok"
	return http.StatusOK
}

// A directory entry is a local grant, not a fresh measurement or a right to build.
type projectLocation struct {
	Project     string     `json:"project"`
	Node        string     `json:"node"`
	LastSuccess *time.Time `json:"last_success_at,omitempty"`
}

func (c controller) locations(name, project string) []projectLocation {
	rows := []projectLocation{}
	for id, nodes := range c.agents[name].projectNodes {
		if project != "" && id != project {
			continue
		}
		for _, node := range nodes {
			if !c.nodes[node].joined(node) {
				continue
			}
			loc := projectLocation{Project: id, Node: node}
			key := event{Source: c.source, Agent: name, Node: node, Project: id, Action: projectAction}
			c.audit.mu.Lock()
			if stamp, found := c.audit.last[key.historyKey()]; found {
				loc.LastSuccess = &stamp
			}
			c.audit.mu.Unlock()
			rows = append(rows, loc)
		}
	}
	slices.SortFunc(rows, func(a, b projectLocation) int {
		if a.Project == b.Project {
			return strings.Compare(a.Node, b.Node)
		}
		return strings.Compare(a.Project, b.Project)
	})
	return rows
}

func (c controller) projects(w http.ResponseWriter, r *http.Request) {
	if r.URL.RawQuery != "" || r.Method != http.MethodGet {
		respond(w, 400, failure{Error: "invalid_project_request"})
		return
	}
	name, _ := c.identify(r)
	if name == "" {
		respond(w, 401, failure{Error: "unauthenticated"})
		return
	}
	respond(w, 200, struct {
		Source   string            `json:"source"`
		Agent    string            `json:"agent"`
		Projects []projectLocation `json:"projects"`
	}{c.source, name, c.locations(name, "")})
}

func (c controller) readProject(w http.ResponseWriter, r *http.Request) {
	project, target := r.PathValue("project"), r.PathValue("node")
	if !validID(project) || (target != "" && !validID(target)) || r.URL.RawQuery != "" || r.Method != http.MethodGet {
		respond(w, 400, failure{Error: "invalid_project_request"})
		return
	}
	id, ok := newRequestID(w)
	if !ok {
		return
	}
	name, _ := c.identify(r)
	e := event{RequestID: id, Action: projectAction, Project: project, Source: c.source, Agent: name, Node: target, Result: "unauthenticated"}
	status := http.StatusUnauthorized
	if name != "" {
		status, e.Result = http.StatusForbidden, "forbidden"
		options := c.locations(name, project)
		if target == "" && len(options) > 1 {
			status, e.Result = http.StatusConflict, "project_node_required"
		} else {
			for _, loc := range options {
				if target == "" || target == loc.Node {
					e.Node = loc.Node
					status = c.nodes[e.Node].query(r, &e)
					break
				}
			}
		}
	}
	if !record(w, c.audit, &e) {
		return
	}
	if status == http.StatusOK {
		respond(w, status, projectSample{project, e.Node, e.RequestID, *e.SampledAt, e.Revision})
	} else {
		respond(w, status, failure{Error: e.Result, Node: e.Node, RequestID: e.RequestID, LastSuccess: e.LastSuccess, FailurePhase: e.FailurePhase})
	}
}
