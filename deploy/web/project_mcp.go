package main

import (
	"bytes"
	"encoding/json"
	"errors"
	"net/http"
	"path/filepath"
	"strings"
)

// Only the operator chooses the executable, workspace and scope ceiling.
// Browser requests can select an existing profile, never a path or program.
func (g *gateway) enableHarness(path string) error {
	var cfg struct {
		Binary, Workspace string
		Scopes            []string
	}
	failed := errors.New("project MCP unavailable")
	if readPrivateConfig(path, &cfg) != nil || !filepath.IsAbs(cfg.Binary) || !filepath.IsAbs(cfg.Workspace) || len(cfg.Scopes) == 0 {
		return failed
	}
	reader := &cognitionReader{binary: cfg.Binary, directory: cfg.Workspace, args: append([]string{"pilot", "bridge", cfg.Workspace}, cfg.Scopes...)}
	data := reader.read([]byte("{\"access\":{\"op\":\"grants\"}}\n"))
	var status struct {
		Project  string
		Profiles []json.RawMessage
	}
	if json.Unmarshal(data, &status) != nil || status.Project == "" || len(status.Profiles) != len(cfg.Scopes) {
		reader.stop()
		return failed
	}
	g.harness = reader
	return nil
}

func projectResponse(w http.ResponseWriter, data []byte) {
	var packet struct {
		Session, Error string
		Reply          json.RawMessage
		Closed         bool
	}
	if json.Unmarshal(data, &packet) != nil {
		w.WriteHeader(503)
		return
	}
	switch packet.Error {
	case "":
	case "stale":
		w.WriteHeader(404)
		return
	case "denied":
		unauthorizedMCP(w)
		return
	case "invalid_request":
		w.WriteHeader(400)
		return
	default:
		w.WriteHeader(503)
		return
	}
	if packet.Closed {
		w.WriteHeader(204)
		return
	}
	if packet.Session != "" {
		if !eventID.MatchString(packet.Session) {
			w.WriteHeader(503)
			return
		}
		w.Header().Set("Mcp-Session-Id", packet.Session)
	}
	if len(packet.Reply) == 0 || bytes.Equal(packet.Reply, []byte("null")) {
		w.WriteHeader(202)
		return
	}
	w.Header().Set("Content-Type", "application/json")
	_, _ = w.Write(packet.Reply)
}

func validSession(r *http.Request) bool {
	values := r.Header.Values("Mcp-Session-Id")
	if len(values) == 0 {
		return r.Method != "DELETE"
	}
	return len(values) == 1 && eventID.MatchString(strings.TrimSpace(values[0]))
}
