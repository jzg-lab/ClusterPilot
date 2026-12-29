package main

import (
	"bytes"
	"compress/gzip"
	"embed"
	"encoding/base64"
	"encoding/json"
	"io"
	"io/fs"
	"mime"
	"net/http"
	"os"
	"strings"
	"time"
)

//go:embed login/*
var loginFiles embed.FS

type gateway struct {
	cognition       cognitionReader
	services        *serviceInventory
	fleet           *serviceFleet
	pairing         *pairing
	backup          *backupManager
	harness         *cognitionReader
	roster          *rosterControl
	network         *network
	sessions        *sessions
	backend, secret string
	client          *http.Client
	assets          fs.FS
	inFlight        chan struct{}
}

func newGateway(backend, secret string) *gateway {
	return &gateway{
		cognition: cognitionReader{binary: "/opt/clusterpilot-web/clusterpilot-cognition", directory: "/var/lib/clusterpilot-web/cognition-20261223-v4"},
		sessions:  newSessions(), backend: backend, secret: secret,
		client: &http.Client{
			Transport:     &http.Transport{MaxConnsPerHost: 24, IdleConnTimeout: 30 * time.Second},
			CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse },
			Timeout:       66 * time.Second,
		},
		assets: os.DirFS("public"), inFlight: make(chan struct{}, 24),
	}
}

var appFiles = map[string]string{
	"/static/terrain.bin":  "static/terrain.bin",
	"/static/cognition.js": "static/cognition.js", "/static/cognition.css": "static/cognition.css",
	"/": "index.html", "/style.css": "style.css", "/static/app.js": "static/app.js", "/static/scene.js": "static/scene.js",
}

func appAction(path string) bool {
	switch path {
	case "/api/inventory", "/api/nodes", "/api/names", "/api/candidates", "/api/hostname", "/api/resources",
		"/api/projects", "/api/revision",
		"/api/chat", "/api/chat/send", "/api/status", "/api/test", "/api/save":
		return true
	}
	return false
}
func reply(w http.ResponseWriter, status int, message string) {
	w.Header().Set("Content-Type", "application/json; charset=utf-8")
	w.WriteHeader(status)
	if status != http.StatusNoContent {
		_ = json.NewEncoder(w).Encode(map[string]string{"error": message})
	}
}

func file(w http.ResponseWriter, r *http.Request, fsys fs.FS, name string) {
	blob, err := fs.ReadFile(fsys, name)
	if err != nil {
		reply(w, 503, "网页资源暂时不可用。")
		return
	}
	switch {
	case strings.HasSuffix(name, ".html"):
		w.Header().Set("Content-Type", "text/html; charset=utf-8")
	case strings.HasSuffix(name, ".css"):
		w.Header().Set("Content-Type", "text/css; charset=utf-8")
	case strings.HasSuffix(name, ".js"):
		w.Header().Set("Content-Type", "text/javascript; charset=utf-8")
	case name == "static/terrain.bin":
		w.Header().Set("Content-Type", "application/octet-stream")
	default:
		reply(w, http.StatusNotFound, "资源不存在。")
		return
	}
	// Only compress fixed, protected assets. Never mix session or API data
	// into the compressed response. The terrain is already gzip-packed.
	if strings.HasPrefix(name, "static/cognition.") {
		w.Header().Set("Vary", "Accept-Encoding")
		for _, coding := range strings.Split(r.Header.Get("Accept-Encoding"), ",") {
			if strings.EqualFold(strings.TrimSpace(coding), "gzip") {
				w.Header().Set("Content-Encoding", "gzip")
				writer, _ := gzip.NewWriterLevel(w, gzip.BestSpeed)
				_, _ = writer.Write(blob)
				_ = writer.Close()
				return
			}
		}
	}
	_, _ = w.Write(blob)
}

func (g *gateway) ServeHTTP(w http.ResponseWriter, r *http.Request) {
	h := w.Header()
	h.Set("Cache-Control", "private, no-store")
	h.Set("Referrer-Policy", "no-referrer")
	h.Set("X-Frame-Options", "DENY")
	h.Set("X-Content-Type-Options", "nosniff")
	h.Set("X-Robots-Tag", "noindex, nofollow")
	h.Set("Strict-Transport-Security", "max-age=86400")
	h.Set("Cross-Origin-Opener-Policy", "same-origin")
	h.Set("Cross-Origin-Resource-Policy", "same-origin")
	h.Set("Content-Security-Policy", "default-src 'self'; img-src 'self' data:; style-src 'self' 'unsafe-inline'; script-src 'self'; object-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'")
	if r.TLS == nil || (r.Host != host && r.Host != host+":443") || r.URL.RawPath != "" || r.URL.IsAbs() {
		http.NotFound(w, r)
		return
	}
	login := readCookie(r, sessionName)
	path := r.URL.Path
	if path == recoveryAPI+"health" && g.backup != nil {
		g.health(w, r)
		return
	}
	if strings.HasPrefix(path, "/pair/v1/") {
		g.servePairing(w, r, "")
		return
	}
	if path == "/mcp" || path == "/mcp/project" {
		g.access(w, r, "")
		return
	}
	if strings.HasPrefix(path, "/inventory/v1/") {
		g.serveCollector(w, r)
		return
	}
	if strings.HasPrefix(path, "/links/") {
		g.exchangeLinks(w, r)
		return
	}
	switch r.Method {
	case "GET", "HEAD":
		if path == "/login.js" || path == "/login.css" {
			file(w, r, loginFiles, "login"+path)
			return
		}
		if path == "/access" || !g.sessions.valid(login, time.Now()) {
			if path == "/" || path == "/access" {
				file(w, r, loginFiles, "login/index.html")
				return
			}
			http.NotFound(w, r)
			return
		}
		if path == "/" {
			view := r.URL.Query().Get("view")
			// The owner build ships one workspace for both spaces. A plain
			// preview build has no project reader or cognition.html.
			if view == "cognition" || view == "" {
				if _, err := fs.Stat(g.assets, "cognition.html"); err == nil || view == "cognition" {
					h.Set("Content-Security-Policy", h.Get("Content-Security-Policy")+"; worker-src blob:")
					file(w, r, g.assets, "cognition.html")
					return
				}
			}
		}
		name, found := appFiles[path]
		if !found {
			http.NotFound(w, r)
			return
		}
		file(w, r, g.assets, name)
		return
	case "POST":
		if len(r.Header.Values("Origin")) != 1 || r.Header.Get("Origin") != origin || r.URL.RawQuery != "" {
			reply(w, 403, "请从本站发起请求。")
			return
		}
	default:
		http.NotFound(w, r)
		return
	}
	media, _, err := mime.ParseMediaType(r.Header.Get("Content-Type"))
	if err != nil || media != "application/json" || r.Header.Get("Content-Encoding") != "" {
		reply(w, 415, "需要 JSON 请求。")
		return
	}
	if path == "/login" || path == "/logout" || strings.HasPrefix(path, "/auth/") {
		g.auth(w, r, login)
		return
	}
	if path == statusPath || path == editPath || path == previewPath || path == reviewPath || publisherPath(path) || rosterPath(path) {
		g.serveNetwork(w, r, login)
		return
	}
	if path == schedulePath {
		g.serveSchedule(w, r, login)
		return
	}
	if path == "/api/pairing" {
		g.servePairing(w, r, login)
		return
	}
	if path == "/api/backup" {
		g.backupRequest(w, r, login)
		return
	}
	if path == "/api/assistant" || path == "/api/assistant/project" {
		g.access(w, r, login)
		return
	}
	if path == "/api/cognition" {
		g.serveCognition(w, r, login)
		return
	}
	if !appAction(path) {
		http.NotFound(w, r)
		return
	}
	if !g.sessions.valid(login, time.Now()) {
		reply(w, 401, "登录已到期，请重新登录。")
		return
	}
	g.forward(w, r)
}

func (g *gateway) forward(w http.ResponseWriter, r *http.Request) {
	select {
	case g.inFlight <- struct{}{}:
		defer func() { <-g.inFlight }()
	default:
		reply(w, 503, "当前请求较多，请稍后再试。")
		return
	}
	body, err := io.ReadAll(http.MaxBytesReader(w, r.Body, 16384))
	if err != nil || !json.Valid(body) {
		reply(w, 400, "请求格式或长度无效。")
		return
	}
	// Create a new request. Never pass browser cookies, authorization, proxy
	// headers, user-provided addresses, or a query string to the local UI.
	req, err := http.NewRequestWithContext(r.Context(), "POST", g.backend+r.URL.Path, bytes.NewReader(body))
	if err != nil {
		reply(w, 502, "本机页面服务未就绪。")
		return
	}
	req.Header.Set("Content-Type", "application/json")
	req.Header.Set("Origin", g.backend)
	req.Header.Set("Authorization", "Bearer "+g.secret)
	if r.URL.Path == "/api/chat/send" {
		if g.pairing != nil {
			req.Header.Set("X-ClusterPilot-Pairing", "1")
		}
		if f := g.fleet; f != nil && f.ready() {
			// Private channel to the local chat process. No credentials in the prompt or browser.
			key := f.reader.read([]byte("{\"chat\":true}\n"))
			if bytes.Equal(key, []byte("null")) {
				req.Header.Set("X-ClusterPilot-Services", origin+"/mcp")
			} else {
				var grant struct{ Token string }
				if json.Unmarshal(key, &grant) == nil && len(grant.Token) == 64 {
					req.Header.Set("X-ClusterPilot-Services", origin+"/mcp "+base64.StdEncoding.EncodeToString(key))
				}
			}
		}
	}
	res, err := g.client.Do(req)
	if err != nil {
		reply(w, 502, "未收到中枢回复，请核实上次操作的结果。")
		return
	}
	defer res.Body.Close()
	data, err := io.ReadAll(io.LimitReader(res.Body, 8<<20+1))
	if err != nil || len(data) > 8<<20 || !json.Valid(data) || (res.StatusCode >= 300 && res.StatusCode < 400) {
		reply(w, 502, "未收到有效的中枢回复。")
		return
	}
	w.Header().Set("Content-Type", "application/json; charset=utf-8")
	// Reuse the owner's existing directory read for the settings link.
	// The link is UI state only. It never selects the collector.
	if r.URL.Path == "/api/inventory" && res.StatusCode == 200 && (g.services != nil || g.fleet != nil || g.pairing != nil) {
		var inventory map[string]json.RawMessage
		if json.Unmarshal(data, &inventory) == nil && inventory != nil {
			if g.pairing != nil {
				inventory["pairing"] = json.RawMessage("true")
			}
			if s := g.services; s != nil && s.active() {
				inventory["service_check"], _ = json.Marshal(s.node)
			}
			if f := g.fleet; f != nil {
				if f.ready() {
					inventory["admin"] = json.RawMessage("true")
				}
				var nodes []string
				for _, s := range f.members {
					if s.active() {
						nodes = append(nodes, s.node)
					}
				}
				inventory["service_checks"], _ = json.Marshal(nodes)
			}
			data, _ = json.Marshal(inventory)
		}
	}
	w.WriteHeader(res.StatusCode)
	_, _ = w.Write(data)
}
