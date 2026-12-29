package main

import (
	"compress/gzip"
	"encoding/json"
	"fmt"
	"golang.org/x/crypto/acme/autocert"
	"io"
	"net/http"
	"net/http/httptest"
	"strings"
	"sync"
	"sync/atomic"
	"testing"
	"testing/fstest"
	"time"
)

func TestOneTimeAndExpiry(t *testing.T) {
	s := newSessions()
	now := time.Now()
	before := s.issue(now)
	active := s.issue(now)
	if value, _ := s.exchange(before, "local", false, signIn{}, now); value != "" {
		t.Fatal("old code worked")
	}
	var success atomic.Int32
	var wg sync.WaitGroup
	for i := 0; i < 8; i++ {
		wg.Add(1)
		go func(i int) {
			defer wg.Done()
			value, _ := s.exchange(strings.ToLower(active), fmt.Sprint(i), false, signIn{}, now)
			if value != "" {
				success.Add(1)
				if !s.valid(value, now) || s.valid(value, now.Add(loginLifetime)) {
					t.Error("wrong login lifetime")
				}
			}
		}(i)
	}
	wg.Wait()
	if success.Load() != 1 {
		t.Fatal("wrong number of sessions")
	}
	expired := s.issue(now)
	if value, _ := s.exchange(expired, "local", false, signIn{}, now.Add(codeLifetime)); value != "" {
		t.Fatal("expired code")
	}
	signedIn, _ := s.exchange(s.issue(now), "desktop", false, signIn{}, now)
	revoked := s.issue(now)
	s.revokeAll()
	if s.valid(signedIn, now) {
		t.Fatal("reset did not sign out")
	}
	if value, _ := s.exchange(revoked, "phone", false, signIn{}, now); value != "" {
		t.Fatal("reset code worked")
	}
}
func TestLimit(t *testing.T) {
	s := newSessions()
	now := time.Now()
	for i := 0; i < 8; i++ {
		s.exchange("", "example", false, signIn{}, now)
	}
	code := s.issue(now)
	if value, err := s.exchange(code, "example", false, signIn{}, now); err != errLimited || value != "" {
		t.Fatal("limit not applied")
	}
	if value, err := s.exchange(code, "example", false, signIn{}, now.Add(time.Minute)); err != nil || value == "" {
		t.Fatal("limit persisted")
	}
}
func TestCognitionFileEncoding(t *testing.T) {
	const content = "const contents = 'test';"
	const name = "static/cognition.js"
	assets := fstest.MapFS{name: {Data: []byte(content)}}
	for _, accept := range []string{"br, gzip, deflate", "", "gzip;q=0, br"} {
		w := httptest.NewRecorder()
		r := httptest.NewRequest("GET", "/"+name, nil)
		r.Header.Set("Accept-Encoding", accept)
		file(w, r, assets, name)
		if w.Header().Get("Vary") != "Accept-Encoding" {
			t.Fatal("missing representation header")
		}
		if accept != "br, gzip, deflate" {
			if w.Header().Get("Content-Encoding") != "" || w.Body.String() != content {
				t.Fatal("unexpected encoding")
			}
			continue
		}
		reader, err := gzip.NewReader(w.Body)
		if err != nil || w.Header().Get("Content-Encoding") != "gzip" {
			t.Fatal("missing gzip encoding")
		}
		got, err := io.ReadAll(reader)
		if err != nil || reader.Close() != nil || string(got) != content {
			t.Fatal("asset changed after decompression")
		}
	}
}

func TestChatPairingHint(t *testing.T) {
	backend := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Header.Get("X-ClusterPilot-Services") != "" {
			t.Error("browser cannot supply an MCP endpoint or grant")
		}
		fmt.Fprintf(w, `{"pairing":%q}`, r.Header.Get("X-ClusterPilot-Pairing"))
	}))
	defer backend.Close()
	g := newGateway(backend.URL, "local-only")
	for _, want := range []string{"", "1"} {
		r := httptest.NewRequest("POST", "/api/chat/send", strings.NewReader("{}"))
		r.Header.Set("X-ClusterPilot-Pairing", "1")
		r.Header.Set("X-ClusterPilot-Services", "https://example.invalid/mcp")
		w := httptest.NewRecorder()
		g.forward(w, r)
		if w.Body.String() != fmt.Sprintf(`{"pairing":%q}`, want) {
			t.Fatalf("unexpected pairing hint %s", w.Body.String())
		}
		g.pairing = &pairing{}
	}
}

func TestOwner(t *testing.T) {
	var count atomic.Int32
	var backend *httptest.Server
	backend = httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		count.Add(1)
		if r.Method != "POST" || r.URL.RequestURI() != "/api/inventory" || r.Header.Get("Authorization") != "Bearer local-only" || r.Header.Get("Origin") != backend.URL || r.Header.Get("Cookie") != "" || r.Header.Get("X-Forwarded-For") != "" {
			t.Error("unexpected upstream request")
		}
		body, err := io.ReadAll(r.Body)
		if err != nil || string(body) != "{}" {
			t.Error("wrong payload")
		}
		fmt.Fprint(w, `{"source":"A"}`)
	}))
	defer backend.Close()
	g := newGateway(backend.URL, "local-only")
	g.assets = fstest.MapFS{"index.html": {Data: []byte("private app")}, "cognition.html": {Data: []byte("private graph")},
		"static/terrain.bin": {Data: []byte("packed terrain")}}
	call := func(method, path, body, cookie, source string, status int) *httptest.ResponseRecorder {
		t.Helper()
		r := httptest.NewRequest(method, origin+path, strings.NewReader(body))
		r.URL.Scheme, r.URL.Host = "", ""
		r.Header.Set("Content-Type", "application/json")
		r.Header.Set("Origin", source)
		r.Header.Set("Authorization", "Bearer discarded")
		r.Header.Set("X-Forwarded-For", "ignored")
		if cookie != "" {
			r.AddCookie(&http.Cookie{Name: sessionName, Value: cookie})
		}
		w := httptest.NewRecorder()
		g.ServeHTTP(w, r)
		if w.Code != status || w.Header().Get("Cache-Control") != "private, no-store" || strings.Contains(w.Body.String(), "local-only") {
			t.Fatalf("unexpected %s %s response: %d", method, path, w.Code)
		}
		return w
	}
	if !strings.Contains(call("GET", "/", "", "", origin, 200).Body.String(), "一次性登录码") {
		t.Fatal("wrong public page")
	}
	call("GET", "/static/app.js", "", "", origin, 404)
	call("GET", "/static/cognition.js", "", "", origin, 404)
	call("GET", "/static/terrain.bin", "", "", origin, 404)
	call("POST", "/api/cognition", `"workspace"`, "", origin, 401)
	if strings.Contains(call("GET", "/?view=cognition", "", "", origin, 200).Body.String(), "private graph") {
		t.Fatal("public graph")
	}
	for _, p := range []string{"inventory", "nodes", "names", "candidates", "hostname", "resources", "chat", "chat/send", "status", "test", "save"} {
		call("POST", "/api/"+p, "{}", "", origin, 401)
	}
	call("POST", "/issue", "{}", "", origin, 404)
	if count.Load() != 0 {
		t.Fatal("unauthenticated upstream traffic")
	}
	control := httptest.NewRecorder()
	g.sessions.control(control, httptest.NewRequest("POST", "http://localhost/issue", nil))
	data, _ := json.Marshal(map[string]string{"code": strings.TrimSpace(control.Body.String())})
	call("POST", "/login", string(data), "", "https://other.invalid", 403)
	w := call("POST", "/login", string(data), "", origin, 204)
	cookies := w.Result().Cookies()
	if len(cookies) != 1 || !cookies[0].HttpOnly || !cookies[0].Secure || cookies[0].SameSite != http.SameSiteStrictMode || cookies[0].Domain != "" || cookies[0].Path != "/" {
		t.Fatal("cookie protections")
	}
	id := cookies[0].Value
	if call("GET", "/static/terrain.bin", "", id, origin, 200).Body.String() != "packed terrain" {
		t.Fatal("missing protected terrain")
	}
	call("POST", "/login", string(data), "", origin, 401)
	if call("GET", "/?view=devices", "", id, origin, 200).Body.String() != "private app" {
		t.Fatal("missing protected page")
	}
	if home := call("GET", "/", "", id, origin, 200); home.Body.String() != "private graph" ||
		!strings.Contains(home.Header().Get("Content-Security-Policy"), "worker-src blob:") {
		t.Fatal("missing two-space workspace")
	}
	if call("GET", "/?view=cognition", "", id, origin, 200).Body.String() != "private graph" {
		t.Fatal("missing protected graph")
	}
	call("POST", "/api/cognition", `"workspace"`, id, "https://other.invalid", 403)
	call("POST", "/api/cognition", "{}\n{}", id, origin, 400)
	call("GET", "/project.json", "", id, origin, 404)
	call("POST", "/api/inventory", "{}", id, "https://other.invalid", 403)
	call("POST", "/api/inventory?bad=yes", "{}", id, origin, 403)
	call("POST", "/api/test", strings.Repeat("x", 16385), id, origin, 400)
	call("POST", "/other", "{}", id, origin, 404)
	call("POST", "/api/inventory", "{}", id, origin, 200)
	call("POST", "/logout", "{}", id, origin, 204)
	call("POST", "/api/cognition", `"workspace"`, id, origin, 401)
	call("POST", "/api/inventory", "{}", id, origin, 401)
	if count.Load() != 1 {
		t.Fatal("unexpected upstream calls")
	}
}
func TestHTTPSOnly(t *testing.T) {
	handler := httpEntry(&autocert.Manager{HostPolicy: autocert.HostWhitelist(host)})
	for _, tc := range []struct {
		method, url string
		status      int
	}{{"GET", "http://" + host + "/", 301}, {"POST", "http://" + host + "/login", 400}, {"GET", "http://other.invalid/", 404}} {
		w := httptest.NewRecorder()
		handler.ServeHTTP(w, httptest.NewRequest(tc.method, tc.url, nil))
		if w.Code != tc.status || (tc.status == 301 && w.Header().Get("Location") != origin+"/") {
			t.Fatalf("unexpected redirect or status %d", w.Code)
		}
	}
}
