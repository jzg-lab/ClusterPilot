package main

import (
	"bytes"
	"context"
	"crypto/sha256"
	"crypto/subtle"
	"crypto/tls"
	"encoding/json"
	"fmt"
	"html/template"
	"io"
	"net"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"syscall"
	"time"
)

// One process on each independent host. A witness has no vault, login,
// membership data, or ability to choose a probe target.
type rescueConfig struct {
	Name        string         `json:"name"`
	URL         string         `json:"url"`
	Listen      string         `json:"listen"`
	Certificate string         `json:"certificate"`
	TLSKey      string         `json:"tls_key"`
	Secret      string         `json:"secret"`
	Primary     recoveryPeer   `json:"primary"`
	Witnesses   []recoveryPeer `json:"witnesses"`
	Storage     string         `json:"storage"`
	Binary      string         `json:"binary"`
	Assets      string         `json:"assets"`
	Key         string         `json:"key"`
	OwnerDigest string         `json:"owner_digest"`
}
type rescue struct {
	rescueConfig
	client      *http.Client
	vault       *vault
	poll, files sync.Mutex
	failures    int
	mu          sync.RWMutex
	active      *recovered
	report      healthReport
}

func prepareRescue(role string, c rescueConfig) (*rescue, error) {
	if !eventName.MatchString(c.Name) || !secureOrigin(c.URL) || !blockID(c.Secret) ||
		!recoveryPeers([]recoveryPeer{c.Primary}, c.Name, c.URL, c.Secret) {
		return nil, archiveError
	}
	s := &rescue{rescueConfig: c, client: recoveryClient(), report: healthReport{State: "unknown", Local: unknown}}
	if role == "witness" {
		if c.Key != "" || c.OwnerDigest != "" || c.Storage != "" || c.Binary != "" || c.Assets != "" || len(c.Witnesses) > 0 {
			return nil, archiveError
		}
		return s, nil
	}
	if role != "rescue" || !blockID(c.OwnerDigest) || !blockID(c.Key) || c.Secret == c.Key || c.Key == c.Primary.Secret || !filepath.IsAbs(c.Assets) ||
		!recoveryPeers(c.Witnesses, c.Name, c.Primary.Name, c.URL, c.Primary.URL, c.Secret, c.Primary.Secret, c.Key) {
		return nil, archiveError
	}
	var err error
	s.vault, err = openVault(c.Storage, c.Primary.Name, c.Binary, c.Key)
	if err != nil {
		return nil, err
	}
	return s, nil
}

func serveRescue(role, path string) error {
	var cfg rescueConfig
	if readPrivateConfig(path, &cfg) != nil {
		return archiveError
	}
	export := role == "restore"
	if export {
		role = "rescue"
	}
	s, err := prepareRescue(role, cfg)
	if err != nil {
		return err
	}
	if s.vault != nil {
		lock, err := os.Open(cfg.Storage)
		if err != nil {
			return err
		}
		defer lock.Close()
		if err = syscall.Flock(int(lock.Fd()), syscall.LOCK_EX|syscall.LOCK_NB); err != nil {
			return err
		}
		if export {
			dir, at, err := s.vault.export()
			if err != nil {
				return err
			}
			fmt.Printf("snapshot=%d directory=%s\n", at, dir)
			return nil
		}
		// An unclean shutdown may have left an expanded, private scratch copy.
		entries, err := os.ReadDir(cfg.Storage)
		if err != nil {
			return err
		}
		for _, e := range entries {
			if e.IsDir() && strings.HasPrefix(e.Name(), ".unpack-") {
				if err = os.RemoveAll(filepath.Join(cfg.Storage, e.Name())); err != nil {
					return err
				}
			}
		}
	}
	if cfg.Listen == "" || !filepath.IsAbs(cfg.Certificate) || !filepath.IsAbs(cfg.TLSKey) {
		return archiveError
	}
	server := server(s)
	server.TLSConfig = &tls.Config{MinVersion: tls.VersionTLS12}
	socket, err := net.Listen("tcp", cfg.Listen)
	if err != nil {
		return err
	}
	defer socket.Close()
	if s.vault != nil {
		ctx, cancel := context.WithCancel(context.Background())
		defer cancel()
		go s.monitor(ctx)
	}
	return server.ServeTLS(socket, cfg.Certificate, cfg.TLSKey)
}

func (s *rescue) ServeHTTP(w http.ResponseWriter, r *http.Request) {
	w.Header().Set("Cache-Control", "private, no-store")
	w.Header().Set("Referrer-Policy", "no-referrer")
	w.Header().Set("X-Content-Type-Options", "nosniff")
	w.Header().Set("Content-Security-Policy", "default-src 'self'; frame-ancestors 'none'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; worker-src blob:; base-uri 'none'")
	if r.TLS == nil || "https://"+r.Host != s.URL || r.URL.RawPath != "" || r.URL.IsAbs() {
		http.NotFound(w, r)
		return
	}
	if op, yes := strings.CutPrefix(r.URL.Path, recoveryAPI); yes {
		if !machineRequest(r, s.Secret) {
			http.NotFound(w, r)
			return
		}
		raw, err := io.ReadAll(http.MaxBytesReader(w, r.Body, 512<<10))
		if err != nil {
			w.WriteHeader(400)
			return
		}
		value, err := s.receive(r.Context(), op, raw)
		if err != nil {
			w.WriteHeader(409)
			return
		}
		w.Header().Set("Content-Type", "application/json")
		_ = json.NewEncoder(w).Encode(map[string]any{"node": s.Name, "result": value})
		return
	}
	if s.vault == nil {
		http.NotFound(w, r)
		return
	}
	user, password, ok := r.BasicAuth()
	digest := sha256.Sum256([]byte(password))
	if !ok || user != "owner" || len(r.Header.Values("Authorization")) != 1 || subtle.ConstantTimeCompare([]byte(fmt.Sprintf("%x", digest)), []byte(s.OwnerDigest)) != 1 {
		w.Header().Set("WWW-Authenticate", `Basic realm="ClusterPilot recovery"`)
		w.WriteHeader(401)
		return
	}
	s.serveView(w, r)
}

func (s *rescue) receive(ctx context.Context, op string, raw []byte) (any, error) {
	if s.vault == nil {
		var q question
		if op != "observe" || json.Unmarshal(raw, &q) != nil || !eventID.MatchString(q.Round) || q.Primary != s.Primary.Name || q.URL != s.Primary.URL {
			return nil, archiveError
		}
		return answer{q, s.Primary.probe(ctx, s.client)}, nil
	}
	s.files.Lock()
	defer s.files.Unlock()
	v := s.vault
	switch op {
	case "missing", "commit":
		var m recoveryManifest
		if json.Unmarshal(raw, &m) != nil || !m.valid(v.primary) {
			return nil, archiveError
		}
		if op == "commit" {
			return true, v.commit(m)
		}
		missing := map[string]bool{}
		for _, ids := range m.Files {
			for _, id := range ids {
				if _, e := v.read("chunks/" + id); e != nil {
					missing[id] = true
				}
			}
		}
		return missing, nil
	case "drill":
		r, e := v.latest()
		if e != nil {
			return nil, e
		}
		defer r.close()
		return r.at, nil
	default:
		id, ok := strings.CutPrefix(op, "chunk/")
		if !ok || !blockID(id) {
			return nil, archiveError
		}
		if _, e := unpack(id, raw); e != nil {
			return nil, e
		}
		return true, v.seal("chunks/"+id, raw)
	}
}

var readinessPage = template.Must(template.New("standby").Parse(`<!doctype html><html lang="zh-CN"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><meta http-equiv="refresh" content="30"><title>ClusterPilot · 备用中枢</title>
<style>body{font:16px/1.7 system-ui;color:#352f2a;background:#fbf8f3;max-width:34rem;margin:10vh auto;padding:0 1.5rem}b,a{color:#994013}h1{font-size:1.7em}p{color:#695d51}li{border-top:1px solid #eae3db;padding:.6rem 0;list-style:none;display:flex;justify-content:space-between}ul{padding:0}small{color:#766d63}a{display:inline-block;margin:10px 1em 0 0}</style>
<b>ClusterPilot · 备用中枢 {{.Name}}</b><h1>{{.Title}}</h1><p>{{.Detail}}</p>
<ul><li>主中枢 {{.Primary}}<span>{{.Local}}</span></li>{{range $node,$vote:=.Votes}}<li>{{$node}} 的检查<span>{{$vote}}</span></li>{{end}}
<li>{{if .Active}}正在使用的备份{{else}}最近提交的备份{{end}}<span>{{.Backup}}</span></li></ul>
<small>{{.Time}} · 北京时间 · 每 30 秒刷新</small>
<div>{{if .Active}}<a href="/">打开只读副本 →</a>{{end}}<a href="{{.Source}}/">访问主站 {{.Primary}} →</a></div></html>`))

func (s *rescue) serveView(w http.ResponseWriter, r *http.Request) {
	s.mu.RLock()
	defer s.mu.RUnlock()
	status := s.report
	if r.Method == "GET" && r.URL.Path == "/api/recovery" {
		w.Header().Set("Content-Type", "application/json")
		_ = json.NewEncoder(w).Encode(status)
		return
	}
	if r.Method == "GET" && r.URL.Path == "/" && (s.active == nil || r.URL.Query().Has("status")) {
		titles := map[string]string{"healthy": "主中枢可用", "checking": "正在复查连接", "unknown": "还不能确认故障", "partition": "其他设备仍能访问主站", "unavailable": "没有能打开的备份", "outage": "已启动只读备用站"}
		detail := "尚未启动备用工作区。需要备用机与所有观察端在同一轮明确报告访问失败。"
		if s.active != nil {
			detail = "可查看备份时的设备和项目关系。现场操作暂停，主站恢复后会自动收起副本。"
		} else if status.State == "healthy" {
			detail = "当前由主站提供服务。备用机保留压缩备份，暂不展开工作区。"
		} else if status.State == "unavailable" {
			detail = "所有设备都未能访问主站，备用机也没有通过校验的副本。请检查备份存储和程序版本。"
		}
		labels := map[observation]string{up: "可访问", down: "访问失败", unknown: "未确认"}
		votes := map[string]string{}
		for node, vote := range status.Votes {
			votes[node] = labels[vote]
		}
		format := func(t time.Time) string { return t.In(scheduleZone).Format("2006-01-02 15:04:05") }
		latest := "尚无备份"
		if s.active != nil {
			latest = format(time.UnixMilli(s.active.at))
		} else if versions, e := s.vault.versions(); e != nil {
			latest = "存储不可用"
		} else if len(versions) > 0 {
			if m, e := s.vault.load(versions[0]); e == nil {
				latest = format(time.UnixMilli(m.Created))
			} else {
				latest = "最新备份需检查"
			}
		}
		stamp := "等待首次检查"
		if status.Checked > 0 {
			stamp = "检查于 " + format(time.Unix(status.Checked, 0))
		}
		w.Header().Set("Content-Type", "text/html; charset=utf-8")
		_ = readinessPage.Execute(w, map[string]any{"Name": s.Name, "Primary": s.Primary.Name, "Local": labels[status.Local], "Title": titles[status.State], "Detail": detail, "Votes": votes, "Time": stamp, "Backup": latest, "Active": s.active != nil, "Source": s.Primary.URL})
		return
	}
	if s.active == nil {
		http.NotFound(w, r)
		return
	}
	if r.Method == "GET" {
		if r.URL.Path == "/" {
			file(w, r, os.DirFS(s.Assets), "cognition.html")
			return
		}
		if name, ok := appFiles[r.URL.Path]; ok && (strings.HasPrefix(name, "static/cognition.") || name == "static/terrain.bin") {
			file(w, r, os.DirFS(s.Assets), name)
			return
		}
	}
	if r.Method != "POST" || len(r.Header.Values("Origin")) != 1 || r.Header.Get("Origin") != s.URL || r.URL.RawQuery != "" || r.Header.Get("Content-Type") != "application/json" {
		http.NotFound(w, r)
		return
	}
	w.Header().Set("Content-Type", "application/json")
	raw, err := io.ReadAll(http.MaxBytesReader(w, r.Body, 131072))
	if err != nil || !json.Valid(raw) {
		w.WriteHeader(400)
		return
	}
	if r.URL.Path != "/api/cognition" {
		w.WriteHeader(403)
		return
	}
	var query map[string]json.RawMessage
	workspace := bytes.Equal(bytes.TrimSpace(raw), []byte(`"workspace"`))
	if !workspace && !bytes.Equal(bytes.TrimSpace(raw), []byte(`"levels"`)) {
		if json.Unmarshal(raw, &query) != nil || len(query) != 1 {
			w.WriteHeader(403)
			return
		}
		for op := range query {
			switch op {
			case "inventory", "directory", "read", "levels", "map", "project", "atlas", "patterns", "patterns_without", "catalog":
			default:
				w.WriteHeader(403)
				return
			}
		}
	}
	line, _ := json.Marshal(map[string]json.RawMessage{"owner": raw})
	data := s.active.reader.read(append(line, '\n'))
	if len(data) == 0 {
		w.WriteHeader(503)
		return
	}
	if workspace {
		var root map[string]json.RawMessage
		if json.Unmarshal(data, &root) != nil || root["at"] == nil {
			w.WriteHeader(503)
			return
		}
		root["recovery"], _ = json.Marshal(map[string]any{"primary": s.Primary.Name, "name": s.Name, "data": s.active.at, "state": status.State})
		data, _ = json.Marshal(root)
	}
	_, _ = w.Write(data)
}
