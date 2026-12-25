package main

import (
	"bytes"
	"crypto/sha256"
	_ "embed"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"mime"
	"net"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"time"
)

//go:embed connect.py
var installer string

type pairing struct {
	Socket, SHA256, Pin      string
	archive, script, command string
}

// Only an administrator may select the approved release and manager socket.
func loadPairing(dir, server string) (*pairing, error) {
	raw, err := os.ReadFile(filepath.Join(dir, "pair.json"))
	var p pairing
	if err != nil || !filepath.IsAbs(dir) || json.Unmarshal(raw, &p) != nil || !filepath.IsAbs(p.Socket) {
		return nil, errors.New("invalid pairing settings")
	}
	pin, err := hex.DecodeString(p.Pin)
	if err != nil || len(pin) != sha256.Size {
		return nil, errors.New("invalid signing pin")
	}
	p.archive = filepath.Join(dir, "linux-amd64.tar.gz")
	archive, err := os.Open(p.archive)
	if err != nil {
		return nil, err
	}
	defer archive.Close()
	h := sha256.New()
	size, err := io.Copy(h, io.LimitReader(archive, 64<<20+1))
	if err != nil || size == 0 || size > 64<<20 || hex.EncodeToString(h.Sum(nil)) != p.SHA256 {
		return nil, errors.New("check Linux release digest")
	}
	p.script = fmt.Sprintf("PIN=%q\nARCHIVE_SHA=%q\n", p.Pin, p.SHA256) + installer
	digest := sha256.Sum256([]byte(p.script))
	p.command = fmt.Sprintf(`python3 -I -c 'import http.client,hashlib; HOST="%s"; c=http.client.HTTPSConnection(HOST,timeout=20); c.request("GET","/pair/v1/connect.py"); s=c.getresponse().read(65536); hashlib.sha256(s).hexdigest()=="%x" or __import__("sys").exit("安装程序校验失败"); exec(s)'`, server, digest)
	return &p, nil
}

func (p *pairing) exchange(packet any) ([]byte, error) {
	c, err := net.DialTimeout("unix", p.Socket, 2*time.Second)
	if err != nil {
		return nil, err
	}
	defer c.Close()
	if err = c.SetDeadline(time.Now().Add(40 * time.Second)); err != nil {
		return nil, err
	}
	if err = json.NewEncoder(c).Encode(packet); err != nil {
		return nil, err
	}
	if err = c.(*net.UnixConn).CloseWrite(); err != nil {
		return nil, err
	}
	return io.ReadAll(io.LimitReader(c, (4<<20)+2048))
}

func (g *gateway) servePairing(w http.ResponseWriter, r *http.Request, login string) {
	owner := r.URL.Path == "/api/pairing"
	if owner && !g.sessions.valid(login, time.Now()) {
		reply(w, 401, "请重新登录。")
		return
	}
	p := g.pairing
	if p == nil {
		if owner {
			w.Header().Set("Content-Type", "application/json")
			_, _ = io.WriteString(w, `{"enabled":false,"devices":[]}`)
		} else {
			http.NotFound(w, r)
		}
		return
	}
	if !g.fleet.ready() {
		reply(w, 503, "正在更新，请稍后再试。")
		return
	}
	key := "owner"
	packet := map[string]any{}
	if !owner {
		if r.URL.RawQuery != "" || r.URL.ForceQuery || len(r.Header.Values("Origin")) != 0 || len(r.Header.Values("Cookie")) != 0 {
			http.NotFound(w, r)
			return
		}
		if r.Method == "GET" && r.URL.Path == "/pair/v1/connect.py" {
			w.Header().Set("Content-Type", "text/plain; charset=utf-8")
			_, _ = io.WriteString(w, p.script)
			return
		}
		media, _, err := mime.ParseMediaType(r.Header.Get("Content-Type"))
		code, ok := strings.CutPrefix(r.Header.Get("Authorization"), "Bearer ")
		if r.Method != "POST" || r.URL.Path != "/pair/v1/device" || err != nil || media != "application/json" ||
			r.Header.Get("Content-Encoding") != "" || len(r.Header.Values("Authorization")) != 1 || !ok || len(code) != 32 {
			http.NotFound(w, r)
			return
		}
		digest := sha256.Sum256([]byte(code))
		packet["digest"] = hex.EncodeToString(digest[:])
		key = "action"
	}
	select {
	case g.inFlight <- struct{}{}:
		defer func() { <-g.inFlight }()
	default:
		w.WriteHeader(503)
		return
	}
	raw, err := io.ReadAll(http.MaxBytesReader(w, r.Body, 16384))
	if err != nil || !json.Valid(raw) {
		reply(w, 400, "请求格式或长度无效。")
		return
	}
	var envelope any
	if owner {
		envelope = map[string]json.RawMessage{key: raw}
	} else {
		packet[key] = json.RawMessage(raw)
		envelope = map[string]any{"device": packet}
	}
	data, err := p.exchange(envelope)
	var resp map[string]json.RawMessage
	if err != nil || json.Unmarshal(data, &resp) != nil || resp == nil || string(resp["error"]) == `"unavailable"` {
		reply(w, 503, "暂时无法核实连接，请稍后重试。")
		return
	}
	if resp["error"] != nil {
		reply(w, 409, "配对信息不匹配、已使用或已过期，请刷新后核对。")
		return
	}
	if owner {
		if !g.sessions.valid(login, time.Now()) {
			reply(w, 401, "请重新登录。")
			return
		}
		resp["enabled"] = json.RawMessage("true")
		// A resumed terminal only needs the public command, never the initial code.
		if resp["code"] != nil || resp["pending"] != nil && !bytes.Equal(resp["pending"], []byte("null")) {
			resp["command"], _ = json.Marshal(p.command)
		}
		data, _ = json.Marshal(resp)
	} else if bytes.Equal(resp["download"], []byte("true")) {
		w.Header().Set("Content-Type", "application/gzip")
		http.ServeFile(w, r, p.archive)
		return
	}
	w.Header().Set("Content-Type", "application/json")
	_, _ = w.Write(data)
}
