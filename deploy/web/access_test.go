package main

import (
	"bytes"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"sync/atomic"
	"testing"
	"time"
)

func atPath(t *testing.T, path string) *sessions {
	t.Helper()
	s := newSessions()
	if err := s.openState(path); err != nil {
		t.Fatal(err)
	}
	return s
}

func signInForTest(t *testing.T, s *sessions, remember bool, now time.Time) string {
	t.Helper()
	login, err := s.exchange(s.handoff(now), "local", true, signIn{name: "Mac Safari", remember: remember}, now)
	if err != nil || login == "" {
		t.Fatal("setup failed", err)
	}
	return login
}

func TestBrowserLifetimeAndRestart(t *testing.T) {
	path := filepath.Join(t.TempDir(), "state.json")
	s := atPath(t, path)
	now := time.Now()
	trusted := signInForTest(t, s, true, now)
	temporary := signInForTest(t, s, false, now)
	if !s.valid(temporary, now) || s.valid(temporary, now.Add(loginLifetime)) || !s.valid(trusted, now.Add(trustLifetime-time.Second)) ||
		s.valid(trusted, now.Add(trustLifetime)) || s.valid(trusted, now.Add(-time.Hour)) {
		t.Fatal("wrong lifetime")
	}
	info, ok := s.access(trusted, now)
	if !ok || len(info.Browsers) != 2 || !info.Fresh {
		t.Fatal("missing entry")
	}
	if err := s.rename(trusted, info.Browsers[0].ID, "外出笔记本", now); err != nil {
		t.Fatal(err)
	}
	if err := s.rename(trusted, info.Browsers[0].ID, "a\nb", now); err != errName {
		t.Fatal("invalid name accepted")
	}
	raw, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}
	file, err := os.Stat(path)
	if err != nil || file.Mode().Perm() != 0600 {
		t.Fatal("requires private storage")
	}
	for _, blocked := range []string{trusted, temporary, info.Browsers[1].ID, "verifiedUntil"} {
		if bytes.Contains(raw, []byte(blocked)) {
			t.Fatal("unexpected durable data")
		}
	}
	s = atPath(t, path)
	if !s.valid(trusted, now) || s.valid(temporary, now) {
		t.Fatal("restart changed authorization")
	}
	info, ok = s.access(trusted, now)
	if !ok || len(info.Browsers) != 1 || info.Browsers[0].Alias != "外出笔记本" || info.Fresh {
		t.Fatal("wrong metadata after restart")
	}
	if _, err := s.remove(trusted, "others", "", now); err != errVerify {
		t.Fatal("missing fresh verification")
	}
	if _, _, err := s.begin(trusted, "", true, false, now); err != errVerify {
		t.Fatal("registration after restart")
	}
	if err := s.revoke(trusted); err != nil {
		t.Fatal(err)
	}
	if atPath(t, path).valid(trusted, now) {
		t.Fatal("revocation not durable")
	}
}

func TestBrowserRemoval(t *testing.T) {
	path := filepath.Join(t.TempDir(), "state.json")
	s := atPath(t, path)
	now := time.Now()
	a := signInForTest(t, s, true, now)
	b := signInForTest(t, s, true, now)
	c := signInForTest(t, s, false, now)
	info, _ := s.access(a, now)
	if _, err := s.remove(a, "browser", info.Browsers[1].ID, now); err != nil {
		t.Fatal(err)
	}
	if !s.valid(a, now) || s.valid(b, now) || !s.valid(c, now) {
		t.Fatal("wrong browser removed")
	}
	if _, err := s.trust(c, now.Add(verifyLifetime)); err != errVerify {
		t.Fatal("promoted old temporary login")
	}
	d, err := s.trust(c, now)
	if err != nil || c == d || s.valid(c, now) || !atPath(t, path).valid(d, now) {
		t.Fatal("failed to rotate login on trust")
	}
	if _, err := s.remove(a, "others", "", now); err != nil || !s.valid(a, now) || s.valid(d, now) {
		t.Fatal("logout others")
	}
	unused := s.handoff(now)
	if _, _, err := s.begin(a, "", true, false, now); err != nil {
		t.Fatal(err)
	}
	if err := s.revokeAll(); err != nil {
		t.Fatal(err)
	}
	if len(s.pending) != 0 || s.valid(a, now) || atPath(t, path).valid(a, now) {
		t.Fatal("pending or durable login survived reset")
	}
	if _, err := s.exchange(unused, "local", true, signIn{}, now); err != errDenied {
		t.Fatal("handoff survived reset")
	}
}

func TestHandoffSingleUse(t *testing.T) {
	s := newSessions()
	now := time.Now()
	code, expired := s.issue(now), s.handoff(now)
	if _, err := s.exchange(expired, "desktop", true, signIn{}, now.Add(transferLifetime)); err != errDenied {
		t.Fatal("expired handoff")
	}
	ticket := s.handoff(now)
	if _, err := s.exchange(ticket, "desktop", false, signIn{}, now); err != errDenied {
		t.Fatal("ticket accepted as recovery code")
	}
	var count atomic.Int32
	var wg sync.WaitGroup
	for i := 0; i < 8; i++ {
		wg.Go(func() {
			if v, _ := s.exchange(ticket, "test", true, signIn{remember: true}, now); v != "" {
				count.Add(1)
			}
		})
	}
	wg.Wait()
	if count.Load() != 1 {
		t.Fatal("handoff must be single-use")
	}
	if _, err := s.exchange(code, "phone", false, signIn{}, now); err != nil {
		t.Fatal("handoff replaced recovery code")
	}
}

func TestProtectRegistrationAndChallenges(t *testing.T) {
	s := newSessions()
	now := time.Now()
	if _, _, err := s.begin("", "", true, false, now); err != errDenied {
		t.Fatal("public registration allowed")
	}
	a := signInForTest(t, s, true, now)
	b := signInForTest(t, s, true, now)
	if _, _, err := s.begin(a, "", true, false, now.Add(verifyLifetime)); err != errVerify {
		t.Fatal("registration allowed without recent proof")
	}
	for _, tc := range []struct {
		account  string
		register bool
		at       time.Time
	}{{a, false, now}, {b, true, now}, {a, true, now.Add(flowLifetime + time.Second)}} {
		_, flow, err := s.begin(a, "", true, false, now)
		if err != nil {
			t.Fatal(err)
		}
		if token, _, err := s.finish(tc.account, flow, "fixture", tc.register, []byte("{}"), tc.at); token != "" || err != errDenied {
			t.Fatal("accepted incorrect challenge context")
		}
		if len(s.pending) != 0 {
			t.Fatal("consumed challenge remained")
		}
	}
	if _, flow, err := s.begin(a, "", true, false, now); err != nil || flow == "" {
		t.Fatal("registration challenge unavailable")
	} else {
		s.revoke(a)
		if _, _, err := s.finish(a, flow, "", true, nil, now); err != errDenied {
			t.Fatal("continued after logout")
		}
	}
	assertion, flow, err := s.begin("", "", false, true, now)
	if err != nil || flow == "" {
		t.Fatal("discoverable login unavailable")
	}
	raw, _ := json.Marshal(assertion)
	if !bytes.Contains(raw, []byte(`"userVerification":"required"`)) || !bytes.Contains(raw, []byte(`"rpId":"`+host+`"`)) ||
		bytes.Contains(raw, []byte("allowCredentials")) {
		t.Fatal("public assertion policy")
	}
}

func TestStorageFailure(t *testing.T) {
	dir := t.TempDir()
	path := filepath.Join(dir, "state.json")
	s := atPath(t, path)
	now := time.Now()
	a := signInForTest(t, s, true, now)
	s.path = filepath.Join(dir, "missing", "state.json")
	if err := s.revoke(a); err == nil || !s.valid(a, now) {
		t.Fatal("acknowledged failed revocation")
	}
	if _, err := s.exchange(s.handoff(now), "test", true, signIn{remember: true}, now); err == nil || len(s.state.Browsers) != 1 {
		t.Fatal("created login with unavailable state")
	}
	if err := os.Chmod(path, 0644); err != nil {
		t.Fatal(err)
	}
	if newSessions().openState(path) == nil {
		t.Fatal("accepted public state")
	}
	if err := os.Chmod(path, 0600); err != nil {
		t.Fatal(err)
	}
	for _, str := range []string{"{", "{}", "null", `{"version":42,"browsers":[]}`} {
		if err := os.WriteFile(path, []byte(str), 0600); err != nil {
			t.Fatal(err)
		}
		if newSessions().openState(path) == nil {
			t.Fatal("accepted invalid state")
		}
	}
}

func TestOwnerHTTPSAccess(t *testing.T) {
	g := newGateway("http://127.0.0.1:0", "private")
	call := func(path, body, login, site string, status int) *httptest.ResponseRecorder {
		t.Helper()
		r := httptest.NewRequest("POST", origin+path, strings.NewReader(body))
		r.URL.Scheme, r.URL.Host = "", ""
		r.Header.Set("Content-Type", "application/json")
		r.Header.Set("Origin", site)
		r.Header.Set("User-Agent", "Mozilla/5.0 (Macintosh) Safari/605")
		r.Header.Set("X-Forwarded-For", "10.247.63.1")
		if login != "" {
			r.AddCookie(&http.Cookie{Name: sessionName, Value: login})
		}
		w := httptest.NewRecorder()
		g.ServeHTTP(w, r)
		if w.Code != status {
			t.Fatalf("%s got %d, want %d", path, w.Code, status)
		}
		return w
	}
	for _, p := range []string{"/auth/access", "/auth/register/start", "/auth/trust", "/auth/remove", "/auth/rename"} {
		call(p, "{}", "", origin, 401)
	}
	call("/handoff", "{}", "", origin, 404)
	ticket := g.sessions.handoff(time.Now())
	payload, _ := json.Marshal(map[string]any{"ticket": ticket, "remember": true})
	call("/auth/connect", string(payload), "", "https://else.invalid", 403)
	w := call("/auth/connect", string(payload), "", origin, 204)
	cookie := w.Result().Cookies()[0]
	if cookie.MaxAge != int(trustLifetime.Seconds()) || !cookie.HttpOnly || !cookie.Secure || cookie.SameSite != http.SameSiteStrictMode ||
		cookie.Path != "/" || cookie.Domain != "" {
		t.Fatal("persistent cookie attributes")
	}
	info := call("/auth/access", "{}", cookie.Value, origin, 200).Body.String()
	for _, term := range []string{"handle", "credential", "digest", cookie.Value, ticket} {
		if strings.Contains(info, term) {
			t.Fatal("private fields in view")
		}
	}
	if !strings.Contains(info, "Mac Safari") {
		t.Fatal("missing label")
	}
	registration := call("/auth/register/start", "{}", cookie.Value, origin, 200)
	if !strings.Contains(registration.Body.String(), `"residentKey":"required"`) || !strings.Contains(registration.Body.String(), `"userVerification":"required"`) {
		t.Fatal("registration configuration")
	}
	call("/auth/connect", string(payload), "", origin, 401)
	call("/logout", "{}", cookie.Value, origin, 204)
	call("/auth/access", "{}", cookie.Value, origin, 401)
}
