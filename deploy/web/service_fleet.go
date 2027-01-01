package main

// Original-network deployment. Every approved collector connects OUT to
// this site's existing HTTPS listener. The owner and Pi never receive a
// machine credential, raw summary upload capability or a command channel.
import (
	"bytes"
	"crypto/sha256"
	"crypto/subtle"
	"encoding/hex"
	"encoding/json"
	"errors"
	"io"
	"net/http"
	"os"
	"path/filepath"
	"sync"
	"time"
)

type serviceFleet struct {
	profiles  profileStore
	reader    cognitionReader
	readyFile string
	members   []*serviceInventory
	byNode    map[string]*serviceInventory
}

type servicePeer struct {
	node    string
	digest  []byte
	waiting sync.Mutex
	jobs    chan inventoryJob
	mu      sync.Mutex
	pending *inventoryJob
}

type inventoryJob struct {
	ID       string `json:"request_id"`
	Deadline int64  `json:"deadline"`
	started  int64
	result   chan json.RawMessage
	allowed  func() bool
}

func (g *gateway) enableFleet(site, dir string) error {
	config := filepath.Join(site, "enrollment.json")
	raw, err := os.ReadFile(config)
	if errors.Is(err, os.ErrNotExist) {
		return nil
	}
	var members []struct {
		Node, Profile, Digest string
		Until                 int64
	}
	fail := errors.New("invalid inventory enrollment")
	if err != nil || len(raw) > 32768 || json.Unmarshal(raw, &members) != nil || len(members) == 0 || len(members) > 16 {
		return fail
	}
	f := &serviceFleet{reader: cognitionReader{binary: filepath.Join(site, "clusterpilot-services"), directory: g.cognition.directory, args: []string{"--fleet", config, dir}}, byNode: map[string]*serviceInventory{}}
	f.readyFile = filepath.Join(site, "inventory.ready")
	shared := &scheduleState{}
	now := time.Now().Unix()
	seen := map[string]bool{}
	for _, m := range members {
		if !eventName.MatchString(m.Node) || !eventName.MatchString(m.Profile) || m.Profile == "sample" || m.Until < 0 || m.Until > now+7*86400 || f.byNode[m.Node] != nil {
			return fail
		}
		s := &serviceInventory{node: m.Node, until: m.Until, auto: true, fleet: f, scheduleState: shared}
		if m.Until != 0 {
			match, e := hex.DecodeString(m.Digest)
			if e != nil || len(match) != sha256.Size || seen[string(match)] {
				return fail
			}
			seen[string(match)] = true
			s.peer = &servicePeer{node: m.Node, digest: match, jobs: make(chan inventoryJob)}
			if err = s.openSchedule(filepath.Join(dir, "schedule.json"), m.Profile, now); err != nil {
				return err
			}
			shared.members = append(shared.members, s)
		} else if m.Digest != "" {
			return fail
		}
		f.members = append(f.members, s)
		f.byNode[s.node] = s
	}
	raw = f.reader.read([]byte("{\"owner\":\"workspace\"}\n"))
	var view struct {
		At          struct{ Workspace string }
		Inventories []struct{ Node string }
	}
	if json.Unmarshal(raw, &view) != nil || len(view.Inventories) != len(members) {
		f.reader.stop()
		return fail
	}
	for _, v := range view.Inventories {
		if f.byNode[v.Node] == nil {
			f.reader.stop()
			return fail
		}
	}
	if !eventName.MatchString(view.At.Workspace) {
		f.reader.stop()
		return fail
	}
	f.profiles.workspace = view.At.Workspace
	f.profiles.path = filepath.Join(dir, "profiles-"+view.At.Workspace+".json")
	g.fleet = f
	for _, s := range shared.members {
		if s.active() {
			go s.loop(g)
		}
	}
	return nil
}

func (f *serviceFleet) owner(g *gateway, body []byte, login string) []byte {
	// All untrusted input stays inside "owner". Only a validated response
	// from the Rust workspace can select an enrolled device to check.
	raw := f.exchangeOwner(body)
	if bytes.Equal(bytes.TrimSpace(body), []byte(`"workspace"`)) {
		var root map[string]json.RawMessage
		var rows []map[string]json.RawMessage
		if json.Unmarshal(raw, &root) != nil || json.Unmarshal(root["inventories"], &rows) != nil {
			return raw
		}
		for _, row := range rows {
			var node string
			if json.Unmarshal(row["node"], &node) != nil {
				return nil
			}
			s := f.byNode[node]
			if s == nil {
				return nil
			}
			if s.active() {
				view := s.view()
				row["schedule"], _ = json.Marshal(view)
				if !view.shouldAsk() {
					row["asking"] = json.RawMessage("[]")
				}
				if view.Last != nil && view.Last.Outcome == "failed" {
					row["unavailable"] = json.RawMessage("true")
				}
			} else {
				row["asking"] = json.RawMessage("[]")
			}
		}
		root["inventories"], _ = json.Marshal(rows)
		if f.ready() {
			root["admin"] = json.RawMessage("true")
		}
		raw, _ = json.Marshal(root)
	} else {
		var req struct {
			Collect bool
			Node    string
		}
		if json.Unmarshal(raw, &req) == nil && req.Collect {
			s := f.byNode[req.Node]
			if s == nil || s.peer == nil || !s.active() {
				return []byte(`{"error":"denied"}`)
			}
			return s.collect(g, login)
		}
	}
	return raw
}

func (v scheduleView) shouldAsk() bool {
	if v.Override != nil {
		return v.Override.Ask
	}
	return v.Defaults.Ask
}

// The release owner enables writes only after the old database is no longer
// an automatic rollback target. Reads and existing collector connections stay up.
func (f *serviceFleet) ready() bool {
	if f == nil {
		return true
	}
	info, err := os.Lstat(f.readyFile)
	return err == nil && info.Mode().IsRegular()
}

func (f *serviceFleet) exchangeOwner(body []byte) []byte {
	if !f.ready() {
		var request map[string]json.RawMessage
		if json.Unmarshal(body, &request) == nil && request["service"] != nil {
			return []byte(`{"error":"denied"}`)
		}
	}
	// Past receipts and owner changes outlive collection grants.
	line, err := json.Marshal(map[string]json.RawMessage{"owner": body})
	if err != nil {
		return nil
	}
	return f.reader.read(append(line, '\n'))
}

func (p *servicePeer) fetch(until int64, allowed func() bool) json.RawMessage {
	begin := time.Now()
	job := inventoryJob{ID: hex.EncodeToString(randomBytes(16)), Deadline: min(until*1000, begin.Add(14*time.Second).UnixMilli()), started: begin.Unix(), allowed: allowed, result: make(chan json.RawMessage, 1)}
	p.mu.Lock()
	p.pending = &job
	p.mu.Unlock()
	defer func() { p.mu.Lock(); p.pending = nil; p.mu.Unlock() }()
	expiry := time.NewTimer(time.Until(time.UnixMilli(job.Deadline)))
	defer expiry.Stop()
	if !allowed() {
		return nil
	}
	select {
	case p.jobs <- job:
	case <-time.After(6 * time.Second):
		return nil
	case <-expiry.C:
		return nil
	}
	select {
	case raw := <-job.result:
		return raw
	case <-expiry.C:
		return nil
	}
}

func (p *servicePeer) accept(raw []byte, now time.Time) bool {
	var payload struct {
		ID       string          `json:"request_id"`
		Services json.RawMessage `json:"services"`
	}
	dec := json.NewDecoder(bytes.NewReader(raw))
	dec.DisallowUnknownFields()
	if !json.Valid(raw) || dec.Decode(&payload) != nil || !eventID.MatchString(payload.ID) || len(payload.Services) > 262144 {
		return false
	}
	var stamp struct {
		Observed int64
		Coverage []struct{ OK bool }
	}
	if json.Unmarshal(payload.Services, &stamp) != nil {
		return false
	}
	available := false
	for _, source := range stamp.Coverage {
		available = available || source.OK
	}
	if !available {
		return false
	}
	p.mu.Lock()
	defer p.mu.Unlock()
	j := p.pending
	if j == nil || payload.ID != j.ID || now.UnixMilli() >= j.Deadline || stamp.Observed < j.started-2 || stamp.Observed > now.Unix() {
		return false
	}
	receipt, err := json.Marshal(map[string]any{"node": p.node, "request_id": j.ID, "services": payload.Services})
	if err != nil {
		return false
	}
	p.pending = nil
	j.result <- receipt
	return true
}

func (g *gateway) serveCollector(w http.ResponseWriter, r *http.Request) {
	if g.fleet == nil || r.Method != "POST" || r.URL.RawQuery != "" || r.Header.Get("Content-Type") != "application/json" ||
		r.Header.Get("Content-Encoding") != "" || len(r.Header.Values("Origin")) != 0 || len(r.Header.Values("Cookie")) != 0 ||
		len(r.Header.Values("Authorization")) != 1 || len(r.Header.Values("X-ClusterPilot-Node")) != 1 {
		http.NotFound(w, r)
		return
	}
	s := g.fleet.byNode[r.Header.Get("X-ClusterPilot-Node")]
	auth := r.Header.Get("Authorization")
	if s == nil || s.peer == nil || !s.active() || len(auth) != 71 || auth[:7] != "Bearer " {
		http.NotFound(w, r)
		return
	}
	p := s.peer
	h := sha256.Sum256([]byte(auth[7:]))
	if subtle.ConstantTimeCompare(h[:], p.digest) != 1 {
		http.NotFound(w, r)
		return
	}
	switch r.URL.Path {
	case "/inventory/v1/wait":
		if r.ContentLength != 0 || !p.waiting.TryLock() {
			w.WriteHeader(409)
			return
		}
		defer p.waiting.Unlock()
		delay := min(50*time.Second, time.Until(time.Unix(s.until, 0)))
		select {
		case <-r.Context().Done():
			return
		case <-time.After(delay):
			w.WriteHeader(204)
		case j := <-p.jobs:
			if !s.active() || !j.allowed() || time.Now().UnixMilli() >= j.Deadline {
				j.result <- nil
				w.WriteHeader(204)
				return
			}
			w.Header().Set("Content-Type", "application/json")
			_ = json.NewEncoder(w).Encode(j)
		}
	case "/inventory/v1/receipt":
		data, err := io.ReadAll(http.MaxBytesReader(w, r.Body, 264192))
		if err != nil || !s.active() || !p.accept(data, time.Now()) {
			w.WriteHeader(409)
			return
		}
		w.WriteHeader(204)
	default:
		http.NotFound(w, r)
	}
}
