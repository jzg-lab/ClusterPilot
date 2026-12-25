package main

import (
	"bytes"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"io"
	"mime"
	"net/http"
	"strings"
	"time"
)

func (g *gateway) access(w http.ResponseWriter, r *http.Request, login string) {
	project := strings.HasSuffix(r.URL.Path, "/project")
	external := r.URL.Path == "/mcp" || r.URL.Path == "/mcp/project"
	closing := project && r.Method == "DELETE"
	packet := map[string]any{}
	bodyKey := "access"
	if external {
		if r.Method != "POST" && !closing {
			w.Header().Set("Allow", "POST")
			if project {
				w.Header().Set("Allow", "POST, DELETE")
			}
			w.WriteHeader(http.StatusMethodNotAllowed)
			return
		}
		if len(r.Header.Values("Origin")) != 0 || len(r.Header.Values("Cookie")) != 0 || r.URL.RawQuery != "" || r.URL.ForceQuery {
			w.WriteHeader(http.StatusForbidden)
			return
		}
		secret, ok := strings.CutPrefix(r.Header.Get("Authorization"), "Bearer ")
		if !ok || len(r.Header.Values("Authorization")) != 1 || len(secret) != 64 {
			unauthorizedMCP(w)
			return
		}
		media, _, err := mime.ParseMediaType(r.Header.Get("Content-Type"))
		if !closing && (err != nil || media != "application/json") || r.Header.Get("Content-Encoding") != "" {
			w.WriteHeader(http.StatusUnsupportedMediaType)
			return
		}
		if values := r.Header.Values("Mcp-Protocol-Version"); len(values) > 0 &&
			(len(values) != 1 || values[0] != "2025-03-26" && values[0] != "2025-06-18" && values[0] != "2025-11-25") {
			w.WriteHeader(http.StatusBadRequest)
			return
		}
		if project {
			if !blockID(secret) {
				unauthorizedMCP(w)
				return
			}
			if !validSession(r) {
				w.WriteHeader(400)
				return
			}
			packet["key"] = secret
			packet["session"] = r.Header.Get("Mcp-Session-Id")
			packet["close"] = closing
		} else {
			hash := sha256.Sum256([]byte(secret))
			packet["mcp_digest"] = hex.EncodeToString(hash[:])
		}
		bodyKey = "request"
	} else if !g.sessions.valid(login, time.Now()) {
		reply(w, 401, "登录已到期，请重新登录。")
		return
	}
	if project && g.harness == nil || !project && g.fleet == nil || !g.fleet.ready() {
		reply(w, 503, "这台中枢暂未开放此项授权。")
		return
	}
	select {
	case g.inFlight <- struct{}{}:
		defer func() { <-g.inFlight }()
	default:
		w.WriteHeader(http.StatusServiceUnavailable)
		return
	}
	limit := int64(16384)
	if project {
		limit = 65536
	}
	raw, err := io.ReadAll(http.MaxBytesReader(w, r.Body, limit))
	if closing {
		if err != nil || len(raw) > 0 {
			w.WriteHeader(400)
			return
		}
		raw = []byte("null")
	}
	if err != nil || !json.Valid(raw) {
		w.WriteHeader(http.StatusBadRequest)
		return
	}
	packet[bodyKey] = json.RawMessage(raw)
	line, err := json.Marshal(packet)
	if err != nil {
		w.WriteHeader(http.StatusBadRequest)
		return
	}
	reader := g.harness
	if !project {
		reader = &g.fleet.reader
	}
	data := reader.read(append(line, '\n'))
	if len(data) == 0 {
		w.WriteHeader(http.StatusServiceUnavailable)
		return
	}
	if external {
		if project {
			projectResponse(w, data)
			return
		}
		var action liveAttempt
		if json.Unmarshal(data, &action) == nil && action.Action != "" {
			data = g.liveCall(r.Context(), packet["mcp_digest"].(string), action)
			if len(data) == 0 {
				unauthorizedMCP(w)
				return
			}
		}
		if bytes.Equal(data, []byte("null")) {
			w.WriteHeader(http.StatusAccepted)
			return
		}
		var envelope struct {
			JSONRPC string
			Error   json.RawMessage
		}
		if json.Unmarshal(data, &envelope) != nil || envelope.JSONRPC != "2.0" {
			if string(envelope.Error) == `"invalid_request"` {
				w.WriteHeader(http.StatusBadRequest)
				return
			}
			unauthorizedMCP(w)
			return
		}
	} else if !g.sessions.valid(login, time.Now()) {
		reply(w, 401, "请重新登录。")
		return
	}
	w.Header().Set("Content-Type", "application/json")
	_, _ = w.Write(data)
}

func unauthorizedMCP(w http.ResponseWriter) {
	w.Header().Set("WWW-Authenticate", `Bearer realm="ClusterPilot"`)
	w.WriteHeader(http.StatusUnauthorized)
}
