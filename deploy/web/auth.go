package main

import (
	"encoding/json"
	"io"
	"net"
	"net/http"
	"net/netip"
	"strings"
	"time"
)

// User-Agent is only used for a readable label, never to authorize a browser.
func browserName(ua string) string {
	platform := ""
	switch {
	case strings.Contains(ua, "iPhone"):
		platform = "iPhone"
	case strings.Contains(ua, "iPad"):
		platform = "iPad"
	case strings.Contains(ua, "Android"):
		platform = "Android"
	case strings.Contains(ua, "Macintosh"):
		platform = "Mac"
	case strings.Contains(ua, "Windows"):
		platform = "Windows"
	case strings.Contains(ua, "Linux"):
		platform = "Linux"
	}
	browser := "浏览器"
	for _, item := range []struct{ pattern, name string }{
		{"Edg/", "Edge"}, {"EdgiOS/", "Edge"}, {"Firefox/", "Firefox"}, {"FxiOS/", "Firefox"},
		{"Chrome/", "Chrome"}, {"CriOS/", "Chrome"}, {"Safari/", "Safari"},
	} {
		if strings.Contains(ua, item.pattern) {
			browser = item.name
			break
		}
	}
	return strings.TrimSpace(platform + " " + browser)
}
func clientSource(r *http.Request) string {
	peer, _, _ := net.SplitHostPort(r.RemoteAddr)
	if addr, e := netip.ParseAddr(peer); e == nil && addr.Is6() {
		peer = netip.PrefixFrom(addr, 64).Masked().String()
	}
	return peer
}
func readCookie(r *http.Request, name string) string {
	if c, e := r.Cookie(name); e == nil {
		return c.Value
	}
	return ""
}

func sendCookie(w http.ResponseWriter, name, value string, ttl time.Duration) {
	age := int(ttl.Seconds())
	if value == "" {
		age = -1
	}
	http.SetCookie(w, &http.Cookie{Name: name, Value: value, Path: "/", HttpOnly: true,
		Secure: true, SameSite: http.SameSiteStrictMode, MaxAge: age})
}
func setSession(w http.ResponseWriter, value string, remember bool) {
	var ttl time.Duration
	if remember {
		ttl = trustLifetime
	}
	sendCookie(w, sessionName, value, ttl)
}

func respondJSON(w http.ResponseWriter, data any) {
	w.Header().Set("Content-Type", "application/json; charset=utf-8")
	_ = json.NewEncoder(w).Encode(data)
}
func authError(w http.ResponseWriter, err error, message string) {
	switch err {
	case errLimited:
		w.Header().Set("Retry-After", "60")
		reply(w, 429, "请等待一分钟后再试。")
	case errVerify:
		reply(w, 403, "请先重新验证身份。")
	case errDenied:
		reply(w, 401, message)
	case errName:
		reply(w, 400, "名称最多 24 个字符，请勿使用控制字符。")
	case errGone:
		reply(w, 409, "这条记录已失效，请刷新页面。")
	case errFull:
		reply(w, 409, "通行密钥已达上限，请先移除一枚不用的密钥。")
	default:
		reply(w, 503, "无法保存登录设置，请稍后重试。")
	}
}

func (g *gateway) auth(w http.ResponseWriter, r *http.Request, login string) {
	path := r.URL.Path
	limit := int64(512)
	if path == "/auth/login/finish" || path == "/auth/register/finish" {
		limit = 32 << 10
	}
	body, err := io.ReadAll(http.MaxBytesReader(w, r.Body, limit))
	var data struct {
		Code     string `json:"code"`
		Ticket   string `json:"ticket"`
		Remember bool   `json:"remember"`
		Kind     string `json:"kind"`
		ID       string `json:"id"`
		Alias    string `json:"alias"`
	}
	if err != nil || json.Unmarshal(body, &data) != nil {
		reply(w, 400, "请求格式或长度无效。")
		return
	}
	name := browserName(r.UserAgent())
	flow := readCookie(r, flowName)
	now := time.Now()
	s := g.sessions
	switch path {
	case "/login", "/auth/connect":
		mac := path == "/auth/connect"
		value, why := data.Code, "登录码无效或已过期，请重新获取。"
		if mac {
			value, why = data.Ticket, "连接已失效，请在管理 Mac 上重新打开启动器。"
		}
		token, err := s.exchange(value, clientSource(r), mac, signIn{login, name, data.Remember}, now)
		if err != nil {
			authError(w, err, why)
			return
		}
		setSession(w, token, data.Remember)
	case "/auth/trust":
		token, err := s.trust(login, now)
		if err != nil {
			authError(w, err, "请重新登录。")
			return
		}
		setSession(w, token, true)
	case "/logout":
		if err := s.revoke(login); err != nil {
			authError(w, err, "")
			return
		}
		setSession(w, "", false)
	case "/auth/status":
		respondJSON(w, map[string]bool{"signedIn": s.valid(login, now)})
		return
	case "/auth/access":
		info, ok := s.access(login, now)
		if !ok {
			reply(w, 401, "请先登录。")
			return
		}
		respondJSON(w, info)
		return
	case "/auth/rename":
		if err := s.rename(login, data.ID, data.Alias, now); err != nil {
			authError(w, err, "请重新登录。")
			return
		}
	case "/auth/remove":
		out, err := s.remove(login, data.Kind, data.ID, now)
		if err != nil {
			authError(w, err, "请重新登录。")
			return
		}
		if out {
			setSession(w, "", false)
		}
		respondJSON(w, map[string]bool{"signedOut": out})
		return
	case "/auth/login/start", "/auth/register/start":
		options, id, err := s.begin(login, flow, path == "/auth/register/start", data.Remember, now)
		if err != nil {
			authError(w, err, "请先登录。")
			return
		}
		sendCookie(w, flowName, id, flowLifetime)
		respondJSON(w, options)
		return
	case "/auth/login/finish", "/auth/register/finish":
		register := path == "/auth/register/finish"
		token, remember, err := s.finish(login, flow, name, register, body, now)
		sendCookie(w, flowName, "", 0)
		if err != nil {
			authError(w, err, "未能验证通行密钥，请重试或使用其他方式。")
			return
		}
		if !register {
			setSession(w, token, remember)
		}
	default:
		http.NotFound(w, r)
		return
	}
	w.WriteHeader(http.StatusNoContent)
}
