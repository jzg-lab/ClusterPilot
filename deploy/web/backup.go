package main

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"os"
	"path/filepath"
	"slices"
	"sync"
	"time"
)

const recoveryAPI = "/recovery/v1/"

type recoveryPeer struct {
	Name   string `json:"name"`
	URL    string `json:"url"`
	Secret string `json:"secret"`
}

func secureOrigin(address string) bool {
	u, err := url.Parse(address)
	return err == nil && u.Scheme == "https" && u.Hostname() != "" && u.User == nil && address == "https://"+u.Host
}

func recoveryPeers(peers []recoveryPeer, exclude ...string) bool {
	seen := map[string]bool{}
	for _, id := range exclude {
		seen[id] = true
	}
	for _, p := range peers {
		if !eventName.MatchString(p.Name) || !secureOrigin(p.URL) || !blockID(p.Secret) || seen[p.Name] || seen[p.URL] || seen[p.Secret] {
			return false
		}
		seen[p.Name], seen[p.URL], seen[p.Secret] = true, true, true
	}
	return len(peers) > 0 && len(peers) <= 32
}

func readPrivateConfig(path string, dest any) error {
	info, err := os.Lstat(path)
	if err != nil || !filepath.IsAbs(path) || !info.Mode().IsRegular() || info.Mode().Perm()&0077 != 0 || info.Size() > 65536 {
		return archiveError
	}
	raw, err := os.ReadFile(path)
	if err != nil || !json.Valid(raw) {
		return archiveError
	}
	dec := json.NewDecoder(bytes.NewReader(raw))
	dec.DisallowUnknownFields()
	return dec.Decode(dest)
}

func recoveryClient() *http.Client {
	return &http.Client{Timeout: 45 * time.Second, CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse }}
}

// The peer is always an administrator-pinned HTTPS origin. Neither a browser
// nor a failed health check can supply a URL or a credential.
func (p recoveryPeer) post(ctx context.Context, c *http.Client, op string, data []byte, out any) error {
	req, err := http.NewRequestWithContext(ctx, "POST", p.URL+recoveryAPI+op, bytes.NewReader(data))
	if err != nil {
		return err
	}
	req.Header.Set("Authorization", "Bearer "+p.Secret)
	req.Header.Set("Content-Type", "application/octet-stream")
	res, err := c.Do(req)
	if err != nil {
		return err
	}
	defer res.Body.Close()
	if res.StatusCode != 200 {
		return archiveError
	}
	raw, err := io.ReadAll(io.LimitReader(res.Body, 1<<20))
	if err != nil {
		return err
	}
	var ack struct {
		Node   string          `json:"node"`
		Result json.RawMessage `json:"result"`
	}
	if json.Unmarshal(raw, &ack) != nil || ack.Node != p.Name || len(ack.Result) == 0 {
		return archiveError
	}
	if out != nil {
		return json.Unmarshal(ack.Result, out)
	}
	if !bytes.Equal(ack.Result, []byte("true")) {
		return archiveError
	}
	return nil
}

type backupPlan struct {
	Target     string `json:"target"`
	Hours      int    `json:"hours"`
	Last       int64  `json:"last"`
	Sent       int64  `json:"sent"`
	Verified   int64  `json:"verified"`
	Next       int64  `json:"next"`
	Failure    string `json:"failure"`
	Drilled    int64  `json:"drilled"`
	DrillError string `json:"drill_error"`
}
type backupConfig struct {
	IncludeProject bool           `json:"include_project"`
	Health         string         `json:"health"`
	Primary        string         `json:"primary"`
	Targets        []recoveryPeer `json:"targets"`
	PiExport       string         `json:"pi_export"`
}
type backupManager struct {
	project *cognitionReader
	backupConfig
	file   string
	client *http.Client
	fleet  *serviceFleet
	mu     sync.Mutex
	plan   backupPlan
	busy   bool
}

func (b *backupManager) target(id string) (recoveryPeer, bool) {
	for _, p := range b.Targets {
		if p.Name == id {
			return p, true
		}
	}
	return recoveryPeer{}, false
}

func (g *gateway) prepareBackups(config string) error {
	if g.fleet == nil {
		return archiveError
	}
	b := &backupManager{project: g.harness, file: filepath.Join(g.fleet.reader.args[2], "backup-plan.json"), client: recoveryClient(), fleet: g.fleet}
	if readPrivateConfig(config, &b.backupConfig) != nil || b.IncludeProject && b.project == nil || !blockID(b.Health) || !eventName.MatchString(b.Primary) || !recoveryPeers(b.Targets, b.Primary, origin, b.Health) || b.PiExport != "" && !filepath.IsAbs(b.PiExport) {
		return archiveError
	}
	if _, err := os.Lstat(b.file); !errors.Is(err, os.ErrNotExist) {
		if readPrivateConfig(b.file, &b.plan) != nil {
			return archiveError
		}
		if _, ok := b.target(b.plan.Target); !ok || !backupHours(b.plan.Hours) {
			return archiveError
		}
	}
	g.backup = b
	return nil
}
func backupHours(n int) bool { return n == 0 || n == 1 || n == 6 || n == 24 }

func (b *backupManager) status() map[string]any {
	b.mu.Lock()
	defer b.mu.Unlock()
	targets := make([]map[string]string, 0, len(b.Targets))
	for _, p := range b.Targets {
		targets = append(targets, map[string]string{"name": p.Name, "url": p.URL})
	}
	return map[string]any{"primary": b.Primary, "targets": targets, "project": b.IncludeProject, "pi": b.PiExport != "", "plan": b.plan, "busy": b.busy}
}

func (b *backupManager) send(ctx context.Context, p recoveryPeer) (int64, int64, error) {
	dir, err := os.MkdirTemp(filepath.Dir(b.file), ".backup-")
	if err != nil {
		return 0, 0, err
	}
	defer os.RemoveAll(dir)
	m, err := b.snapshot(ctx, dir)
	if err != nil {
		return 0, 0, err
	}
	if err = m.index(dir); err != nil {
		return 0, 0, err
	}
	raw, err := json.Marshal(m)
	if err != nil {
		return 0, 0, err
	}
	var missing map[string]bool
	if err = p.post(ctx, b.client, "missing", raw, &missing); err != nil {
		return 0, 0, err
	}
	var sent int64
	buf := make([]byte, blockSize)
	for name, ids := range m.Files {
		f, err := os.Open(filepath.Join(dir, name))
		if err != nil {
			return 0, 0, err
		}
		defer f.Close()
		size, e := chunkSize(f)
		if e != nil {
			return 0, 0, e
		}
		for i, id := range ids {
			if !missing[id] {
				continue
			}
			n, e := f.ReadAt(buf[:size], int64(i*size))
			if e != nil && e != io.EOF || blockDigest(buf[:n]) != id {
				return 0, 0, archiveError
			}
			packed, e := compressed(buf[:n])
			if e != nil {
				return 0, 0, e
			}
			if err = p.post(ctx, b.client, "chunk/"+id, packed, nil); err != nil {
				return 0, 0, err
			}
			sent += int64(len(packed))
			delete(missing, id)
		}
	}
	if len(missing) != 0 || !b.fleet.ready() {
		return 0, 0, archiveError
	}
	if err = p.post(ctx, b.client, "commit", raw, nil); err != nil {
		return 0, 0, err
	}
	return m.Created, sent, nil
}

func (b *backupManager) run(op, target string, hours int) error {
	p, ok := b.target(target)
	if !ok || !backupHours(hours) || !b.fleet.ready() {
		return archiveError
	}
	b.mu.Lock()
	plan := b.plan
	if b.busy || op == "drill" && plan.Last == 0 || op != "save" && plan.Target != target || op == "due" && (plan.Hours == 0 || plan.Next > time.Now().Unix()) {
		b.mu.Unlock()
		return archiveError
	}
	b.busy = true
	b.mu.Unlock()
	if op == "now" || op == "drill" {
		go func() {
			if b.execute(op, p, plan, hours) != nil {
				fmt.Println("recovery job not confirmed")
			}
		}()
		return nil
	}
	return b.execute(op, p, plan, hours)
}
func (b *backupManager) execute(op string, p recoveryPeer, plan backupPlan, hours int) error {
	defer func() { b.mu.Lock(); b.busy = false; b.mu.Unlock() }()
	ctx, cancel := context.WithTimeout(context.Background(), 15*time.Minute)
	defer cancel()
	var err error
	now := time.Now().Unix()
	switch op {
	case "save":
		if plan.Target != p.Name {
			plan = backupPlan{Target: p.Name}
		}
		plan.Hours = hours
		plan.Next = 0
		if hours != 0 {
			plan.Next = now
		}
	case "drill":
		var stamp int64
		err = p.post(ctx, b.client, "drill", nil, &stamp)
		if err == nil && stamp != plan.Last {
			err = archiveError
		}
		if err != nil {
			plan.DrillError = "恢复演练未通过，请核对备用机上的最新备份。"
		} else {
			plan.Drilled = time.Now().Unix()
			plan.DrillError = ""
		}
	case "due", "now":
		var stamp, sent int64
		stamp, sent, err = b.send(ctx, p)
		if err != nil {
			plan.Failure = "本次备份未确认，已保留上次记录。请检查备用机和剩余空间。"
			if plan.Hours != 0 {
				plan.Next = time.Now().Add(5 * time.Minute).Unix()
			}
		} else {
			plan.Last, plan.Sent, plan.Failure = stamp, sent, ""
			plan.Verified = time.Now().Unix()
			if plan.Hours != 0 {
				plan.Next = now + int64(plan.Hours)*3600
			}
		}
	default:
		return archiveError
	}
	if e := privateJSON(b.file, plan); e != nil {
		b.mu.Lock()
		b.plan.Failure = "无法保存计划或状态，请检查主站可用空间和文件权限。"
		b.mu.Unlock()
		return e
	}
	b.mu.Lock()
	b.plan = plan
	b.mu.Unlock()
	return err
}
func (b *backupManager) tick() {
	b.mu.Lock()
	p := b.plan
	b.mu.Unlock()
	if p.Hours != 0 && p.Next <= time.Now().Unix() {
		_ = b.run("due", p.Target, p.Hours)
	}
}
func (b *backupManager) loop() {
	t := time.NewTicker(time.Minute)
	defer t.Stop()
	for {
		b.tick()
		<-t.C
	}
}

func (g *gateway) backupRequest(w http.ResponseWriter, r *http.Request, login string) {
	if !g.sessions.valid(login, time.Now()) {
		reply(w, 401, "请重新登录。")
		return
	}
	b := g.backup
	if b == nil || !g.fleet.ready() {
		reply(w, 503, "尚未配置备用中枢。")
		return
	}
	var req struct {
		Op, Target string
		Hours      *int
	}
	input := json.NewDecoder(http.MaxBytesReader(w, r.Body, 2048))
	input.DisallowUnknownFields()
	if input.Decode(&req) != nil || input.Decode(new(any)) != io.EOF || req.Op == "save" && req.Hours == nil || !slices.Contains([]string{"status", "save", "now", "drill"}, req.Op) {
		reply(w, 400, "操作无效。")
		return
	}
	hours := 0
	if req.Hours != nil {
		hours = *req.Hours
	}
	if req.Op != "status" && b.run(req.Op, req.Target, hours) != nil {
		reply(w, 409, "请先保存目标，或等当前任务结束。")
		return
	}
	w.Header().Set("Content-Type", "application/json")
	_ = json.NewEncoder(w).Encode(b.status())
}
