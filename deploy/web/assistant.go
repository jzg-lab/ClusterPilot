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
	external := r.URL.Path == "/mcp"
	packet := map[string]any{}
	bodyKey := "access"
	if external {
		if r.Method != "POST" {
			w.Header().Set("Allow", "POST")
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
		if err != nil || media != "application/json" || r.Header.Get("Content-Encoding") != "" {
			w.WriteHeader(http.StatusUnsupportedMediaType)
			return
		}
		if values := r.Header.Values("Mcp-Protocol-Version"); len(values) > 0 &&
			(len(values) != 1 || values[0] != "2025-03-26" && values[0] != "2025-06-18" && values[0] != "2025-11-25") {
			w.WriteHeader(http.StatusBadRequest)
			return
		}
		hash := sha256.Sum256([]byte(secret))
		packet["mcp_digest"] = hex.EncodeToString(hash[:])
		bodyKey = "request"
	} else if !g.sessions.valid(login, time.Now()) {
		reply(w, 401, "登录已到期，请重新登录。")
		return
	}
	if g.fleet == nil || !g.fleet.ready() {
		reply(w, 503, "这台中枢还没有开放清单授权。")
		return
	}
	select {
	case g.inFlight <- struct{}{}:
		defer func() { <-g.inFlight }()
	default:
		w.WriteHeader(http.StatusServiceUnavailable)
		return
	}
	raw, err := io.ReadAll(http.MaxBytesReader(w, r.Body, 16384))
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
	data := g.fleet.reader.read(append(line, '\n'))
	if len(data) == 0 {
		w.WriteHeader(http.StatusServiceUnavailable)
		return
	}
	if external {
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
