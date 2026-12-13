package main

import (
	"crypto/rand"
	"crypto/subtle"
	"crypto/tls"
	"encoding/hex"
	"encoding/json"
	"errors"
	"io"
	"log"
	"net"
	"net/http"
	"net/url"
	"os"
	"slices"
	"strconv"
	"strings"
	"time"
)

const requestIDHeader = "X-Request-ID"
const deadlineHeader = "X-ClusterPilot-Deadline-Ms"
const readTimeout = 8 * time.Second

type sample struct {
	RequestID string    `json:"request_id"`
	Hostname  string    `json:"hostname"`
	SampledAt time.Time `json:"sampled_at"`
}

type failure struct {
	Error        string     `json:"error"`
	Node         string     `json:"node,omitempty"`
	RequestID    string     `json:"request_id,omitempty"`
	LastSuccess  *time.Time `json:"last_success_at"`
	FailurePhase string     `json:"failure_phase,omitempty"`
}

func respond(w http.ResponseWriter, status int, body any) {
	w.Header().Set("Content-Type", "application/json")
	w.Header().Set("Cache-Control", "no-store")
	w.WriteHeader(status)
	if err := json.NewEncoder(w).Encode(body); err != nil {
		log.Printf("write response: %v", err)
	}
}

func authenticated(r *http.Request, expected string) bool {
	headers := r.Header.Values("Authorization")
	if len(headers) != 1 {
		return false
	}
	token, ok := strings.CutPrefix(headers[0], "Bearer ")
	return ok && subtle.ConstantTimeCompare([]byte(token), []byte(expected)) == 1
}

func record(w http.ResponseWriter, audit *journal, entry *event) bool {
	if err := audit.record(entry); err != nil {
		log.Printf("record %s: %v", entry.RequestID, err)
		respond(w, http.StatusServiceUnavailable, failure{Error: "audit_unavailable", RequestID: entry.RequestID})
		return false
	}
	return true
}

func nodeHandler(token string, audit *journal) http.Handler {
	mux := http.NewServeMux()
	mux.HandleFunc("GET /v1/hostname", func(w http.ResponseWriter, r *http.Request) {
		entry := event{Result: "unauthenticated"}
		requestID := r.Header.Get(requestIDHeader)
		if isHex(requestID, 16) && len(r.Header.Values(requestIDHeader)) == 1 {
			entry.RequestID = requestID
		}
		status := http.StatusUnauthorized
		if authenticated(r, token) {
			entry.Agent = "controller"
			entry.Result, status = "invalid_request_id", http.StatusBadRequest
			if entry.RequestID != "" {
				if d := r.Header.Values(deadlineHeader); len(d) > 0 {
					ms, err := strconv.ParseInt(d[0], 10, 64)
					now := time.Now().UnixMilli()
					switch {
					case len(d) != 1 || len(d[0]) != 13 || d[0][0] < '0' || d[0][0] > '9' || err != nil || ms > now+120000:
						entry.Result, status = "invalid_deadline", http.StatusBadRequest
					case ms <= now:
						entry.Result, entry.DeadlineMS, status = "request_expired", ms, http.StatusRequestTimeout
					default:
						entry.DeadlineMS = ms
					}
					if entry.Result == "invalid_deadline" || entry.Result == "request_expired" {
						if record(w, audit, &entry) {
							respond(w, status, failure{Error: entry.Result, RequestID: entry.RequestID})
						}
						return
					}
				}
				entry.Result, status = "node_error", http.StatusInternalServerError
				if hostname, err := os.Hostname(); err == nil && hostname != "" {
					now := time.Now().UTC()
					entry.Hostname, entry.SampledAt = hostname, &now
					entry.Result, status = "ok", http.StatusOK
				}
			}
		}
		if !record(w, audit, &entry) {
			return
		}
		if status == http.StatusOK {
			respond(w, status, sample{entry.RequestID, entry.Hostname, *entry.SampledAt})
			return
		}
		respond(w, status, failure{Error: entry.Result, RequestID: entry.RequestID})
	})
	return mux
}

type upstream struct {
	discardIdleBeforeRead     bool
	agentTokens               map[string]string
	kind, location, privateIP string
	membershipFile            string
	url                       string
	token                     string
	client                    *http.Client
}

func (node upstream) joined(id string) bool {
	if node.membershipFile == "" {
		return true
	}
	_, err := readMember(node.membershipFile, id)
	return err == nil
}

func (node upstream) query(r *http.Request, entry *event) int {
	address := node.url
	if entry.Action == projectAction {
		address = strings.TrimSuffix(address, "/v1/hostname") + "/v1/projects/" + entry.Project + "/revision"
	} else if entry.Action == "resources" {
		address = strings.TrimSuffix(address, "/v1/hostname") + "/v1/resources"
	}
	request, err := http.NewRequestWithContext(r.Context(), http.MethodGet, address, nil)
	if err != nil {
		entry.Result = "node_error"
		return http.StatusBadGateway
	}
	token := node.token
	if node.agentTokens != nil {
		token = node.agentTokens[entry.Agent]
		if token == "" {
			entry.Result = "forbidden"
			return http.StatusForbidden
		}
	}
	request.Header.Set("Authorization", "Bearer "+token)
	request.Header.Set(requestIDHeader, entry.RequestID)
	deadline := time.Now().Add(readTimeout)
	if d, ok := r.Context().Deadline(); ok && d.Before(deadline) {
		deadline = d
	}
	entry.DeadlineMS = deadline.UnixMilli()
	request.Header.Set(deadlineHeader, strconv.FormatInt(entry.DeadlineMS, 10))
	// A restarted overlay may already have a route while the former idle
	// stream is still unusable. This option affects only this target's idle
	// connections, before sending. Never replay an uncertain request.
	if node.discardIdleBeforeRead {
		node.client.CloseIdleConnections()
	}
	response, err := node.client.Do(request)
	if err != nil {
		entry.Result, entry.FailurePhase = transportFailure(err)
		return http.StatusBadGateway
	}
	defer response.Body.Close()
	entry.Result = "node_error"
	if response.StatusCode == http.StatusRequestTimeout || response.StatusCode == http.StatusBadRequest {
		var reason failure
		if data, err := io.ReadAll(io.LimitReader(response.Body, 1025)); err == nil && len(data) <= 1024 &&
			json.Unmarshal(data, &reason) == nil && reason.RequestID == entry.RequestID {
			if response.StatusCode == http.StatusRequestTimeout && reason.Error == "request_expired" {
				entry.Result, entry.FailurePhase = reason.Error, "before_execution"
				return http.StatusGatewayTimeout
			}
			if response.StatusCode == http.StatusBadRequest && reason.Error == "invalid_deadline" {
				entry.Result, entry.FailurePhase = "node_error", "invalid_deadline"
			}
		}
		return http.StatusBadGateway
	}
	if response.StatusCode == http.StatusForbidden {
		entry.Result = "forbidden"
		var reason failure
		if data, err := io.ReadAll(io.LimitReader(response.Body, 1025)); err == nil && len(data) <= 1024 &&
			json.Unmarshal(data, &reason) == nil && reason.RequestID == entry.RequestID {
			switch reason.Error {
			case "read_window_missing", "read_window_withdrawn", "read_window_expired":
				entry.Result, entry.FailurePhase = reason.Error, "authorization"
			}
		}
		return http.StatusForbidden
	}
	if response.StatusCode == http.StatusUnauthorized {
		entry.Result = "service_identity_error"
		return http.StatusBadGateway
	}
	if response.StatusCode != http.StatusOK && response.StatusCode != http.StatusServiceUnavailable {
		return http.StatusBadGateway
	}
	const maxSampleSize = 4096
	data, err := io.ReadAll(io.LimitReader(response.Body, maxSampleSize+1))
	if err != nil {
		entry.Result, entry.FailurePhase = transportFailure(err)
		if entry.FailurePhase == "transport" {
			entry.FailurePhase = "incomplete_response"
		}
		return http.StatusBadGateway
	}
	if response.StatusCode == http.StatusServiceUnavailable {
		var reason failure
		if len(data) <= 1024 && json.Unmarshal(data, &reason) == nil && reason.RequestID == entry.RequestID &&
			(reason.Error == "clock_uncertain" || reason.Error == "read_window_unavailable") {
			entry.Result, entry.FailurePhase = reason.Error, "authorization"
			return http.StatusServiceUnavailable
		}
		if entry.Action != projectAction {
			return http.StatusBadGateway
		}
	}
	if entry.Action == projectAction {
		if len(data) > maxSampleSize {
			return http.StatusBadGateway
		}
		return projectResponse(data, response.StatusCode, entry)
	}
	if entry.Action == "resources" {
		var result capacitySample
		if len(data) > maxSampleSize || json.Unmarshal(data, &result) != nil || result.RequestID != entry.RequestID || !result.valid(time.Now()) {
			return http.StatusBadGateway
		}
		entry.Result, entry.Resources, entry.SampledAt = "ok", result.Resources, &result.SampledAt
		return http.StatusOK
	}
	var result sample
	if len(data) > maxSampleSize || json.Unmarshal(data, &result) != nil ||
		result.RequestID != entry.RequestID || result.Hostname == "" || result.SampledAt.IsZero() {
		return http.StatusBadGateway
	}
	entry.Result, entry.Hostname, entry.SampledAt = "ok", result.Hostname, &result.SampledAt
	return http.StatusOK
}

func transportFailure(err error) (result, phase string) {
	var verification *tls.CertificateVerificationError
	var dns *net.DNSError
	var network net.Error
	switch {
	case errors.As(err, &verification):
		return "node_identity_error", "tls_identity"
	case errors.As(err, &dns):
		return "unreachable", "name_resolution"
	case errors.As(err, &network) && network.Timeout():
		return "unreachable", "transport_timeout"
	default:
		return "unreachable", "transport"
	}
}

type agent struct {
	projectNodes  map[string][]string
	token         string
	nodes         []string
	resourceNodes []string
}

type controller struct {
	roster         *rosterConfig
	windows        []windowPlan
	signWindow     func(windowGrant) signedWindow
	source         string
	inventoryToken string
	agents         map[string]agent
	nodes          map[string]upstream
	audit          *journal
}

func (c controller) identify(r *http.Request) (string, []string) {
	for name, agent := range c.agents {
		if authenticated(r, agent.token) {
			return name, agent.nodes
		}
	}
	return "", nil
}

func (c controller) handler() http.Handler {
	mux := http.NewServeMux()
	mux.HandleFunc("GET /v1/nodes", func(w http.ResponseWriter, r *http.Request) {
		name, nodes := c.identify(r)
		if name == "" {
			respond(w, http.StatusUnauthorized, failure{Error: "unauthenticated"})
			return
		}
		visible := make([]string, 0, len(nodes))
		for _, id := range nodes {
			if c.nodes[id].joined(id) {
				visible = append(visible, id)
			}
		}
		var resources []string
		for _, id := range c.agents[name].resourceNodes {
			if c.nodes[id].joined(id) {
				resources = append(resources, id)
			}
		}
		respond(w, http.StatusOK, struct {
			Agent         string   `json:"agent"`
			Nodes         []string `json:"nodes"`
			ResourceNodes []string `json:"resource_nodes,omitempty"`
		}{Agent: name, Nodes: visible, ResourceNodes: resources})
	})
	if c.inventoryToken != "" {
		mux.HandleFunc("GET /v1/inventory", c.inventory)
	}
	mux.HandleFunc("GET /v1/nodes/{node}/hostname", c.readAction("hostname"))
	mux.HandleFunc("GET /v1/nodes/{node}/resources", c.readAction("resources"))
	mux.HandleFunc("GET /v1/projects", c.projects)
	mux.HandleFunc("GET /v1/projects/{project}/revision", c.readProject)
	mux.HandleFunc("GET /v1/nodes/{node}/projects/{project}/revision", c.readProject)
	mux.HandleFunc("GET /v1/nodes/{node}/projects/{project}/history", c.projectHistory)
	mux.HandleFunc("GET /v1/candidates", c.candidates)
	return mux
}

// Inventory is owner-only. Agents still discover only their own joined, granted nodes.
func (c controller) inventory(w http.ResponseWriter, r *http.Request) {
	if !authenticated(r, c.inventoryToken) {
		respond(w, http.StatusUnauthorized, failure{Error: "unauthenticated"})
		return
	}
	type device struct {
		ReadWindows    []windowReport    `json:"read_windows,omitempty"`
		Projects       []projectLocation `json:"projects,omitempty"`
		Source         string            `json:"source"`
		Kind           string            `json:"kind,omitempty"`
		Location       string            `json:"location,omitempty"`
		IP             string            `json:"private_ip,omitempty"`
		ID             string            `json:"id"`
		Host           string            `json:"private_host"`
		Agents         []string          `json:"agents"`
		ResourceAgents []string          `json:"resource_agents,omitempty"`
		Capacity       *event            `json:"capacity,omitempty"`
		Latest         *event            `json:"latest,omitempty"`
		LastSuccess    *time.Time        `json:"last_success,omitempty"`
	}
	projects := make(map[string][]projectLocation)
	for _, loc := range c.locations("management", "") {
		projects[loc.Node] = append(projects[loc.Node], loc)
	}
	devices := make([]device, 0, len(c.nodes))
	for id, node := range c.nodes {
		if !node.joined(id) {
			continue
		}
		endpoint, _ := url.Parse(node.url)
		d := device{ReadWindows: c.windowReports(id), Projects: projects[id], Source: c.source, Kind: node.kind, Location: node.location, IP: node.privateIP, ID: id, Host: endpoint.Hostname(), Agents: []string{}}
		for name, agent := range c.agents {
			if slices.Contains(agent.nodes, id) {
				d.Agents = append(d.Agents, name)
			}
			if slices.Contains(agent.resourceNodes, id) {
				d.ResourceAgents = append(d.ResourceAgents, name)
			}
		}
		slices.Sort(d.Agents)
		slices.Sort(d.ResourceAgents)
		key := historyKey{source: c.source, node: id, action: "hostname"}
		c.audit.mu.Lock()
		if latest, ok := c.audit.latest[key]; ok {
			d.Latest = &latest
		}
		if t, ok := c.audit.last[key]; ok {
			d.LastSuccess = &t
		}
		if slices.Contains(d.ResourceAgents, "management") {
			key.agent, key.action = "management", "resources"
			if current, ok := c.audit.latest[key]; ok {
				d.Capacity = &current
			}
		}
		c.audit.mu.Unlock()
		devices = append(devices, d)
	}
	slices.SortFunc(devices, func(a, b device) int { return strings.Compare(a.ID, b.ID) })
	respond(w, http.StatusOK, devices)
}

func (c controller) readAction(action string) http.HandlerFunc {
	return func(w http.ResponseWriter, r *http.Request) {
		target := r.PathValue("node")
		if !validID(target) {
			respond(w, http.StatusBadRequest, failure{Error: "invalid_node_id"})
			return
		}
		requestID, ok := newRequestID(w)
		if !ok {
			return
		}
		name, grants := c.identify(r)
		if action == "resources" {
			grants = c.agents[name].resourceNodes
		}
		entry := event{
			RequestID: requestID,
			Action:    action, Source: c.source,
			Agent:  name,
			Node:   target,
			Result: "unauthenticated",
		}
		status := http.StatusUnauthorized
		if name != "" {
			entry.Result, status = "forbidden", http.StatusForbidden
			if slices.Contains(grants, entry.Node) && c.nodes[entry.Node].joined(entry.Node) {
				status = c.nodes[entry.Node].query(r, &entry)
			}
		}
		if !record(w, c.audit, &entry) {
			return
		}
		if status == http.StatusOK {
			if action == "resources" {
				respond(w, status, capacitySample{Node: entry.Node, RequestID: entry.RequestID, SampledAt: *entry.SampledAt, Resources: entry.Resources})
				return
			}
			respond(w, status, struct {
				Node string `json:"node"`
				sample
			}{entry.Node, sample{entry.RequestID, entry.Hostname, *entry.SampledAt}})
			return
		}
		respond(w, status, failure{Error: entry.Result, Node: entry.Node, RequestID: entry.RequestID,
			LastSuccess: entry.LastSuccess, FailurePhase: entry.FailurePhase})
	}
}

func newRequestID(w http.ResponseWriter) (string, bool) {
	var id [16]byte
	if _, err := rand.Read(id[:]); err != nil {
		respond(w, http.StatusServiceUnavailable, failure{Error: "request_id_unavailable"})
		return "", false
	}
	return hex.EncodeToString(id[:]), true
}
