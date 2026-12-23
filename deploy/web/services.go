package main

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"io"
	"log"
	"net/http"
	"os"
	"regexp"
	"strconv"
	"sync"
	"time"
)

// One owner-selected device per durable workspace. Neither browser requests
// nor graph facts choose a backend, device, path, schedule or collector report.
type serviceInventory struct {
	node       string
	until      int64
	auto       bool
	reader     cognitionReader
	collecting sync.Mutex
	state      sync.Mutex
	failed     bool
}

func (g *gateway) enableServices() error {
	node := os.Getenv("CP_SERVICE_NODE")
	if node == "" {
		return nil
	}
	profile := os.Getenv("CP_SERVICE_PROFILE")
	until, err := strconv.ParseInt(os.Getenv("CP_SERVICE_UNTIL"), 10, 64)
	valid := regexp.MustCompile("^[A-Za-z0-9_-]{1,64}$")
	if err != nil || !valid.MatchString(node) || !valid.MatchString(profile) || profile == "sample" || until > time.Now().Unix()+7*86400 {
		return errors.New("invalid service inventory enrollment")
	}
	if until <= time.Now().Unix() {
		return nil
	}
	dir := "/var/lib/clusterpilot-web/services-" + profile
	if err := os.MkdirAll(dir, 0700); err != nil {
		return err
	}
	s := &serviceInventory{node: node, until: until, auto: os.Getenv("CP_SERVICE_AUTO") == "1",
		reader: cognitionReader{binary: "/opt/clusterpilot-web/clusterpilot-services", directory: g.cognition.directory,
			args: []string{node, profile, strconv.FormatInt(until, 10), dir}}}
	g.services = s
	go func() {
		for s.active() {
			if s.auto {
				var result struct{ Error string }
				if json.Unmarshal(s.collect(g, ""), &result) != nil || result.Error != "" {
					log.Print("service summary unavailable")
				}
			}
			time.Sleep(min(5*time.Minute, time.Until(time.Unix(until, 0))))
		}
		s.reader.mu.Lock()
		defer s.reader.mu.Unlock()
		s.reader.stop()
	}()
	return nil
}

func (s *serviceInventory) active() bool { return time.Now().Unix() < s.until }

func (s *serviceInventory) exchange(kind string, body json.RawMessage) []byte {
	line, err := json.Marshal(map[string]json.RawMessage{kind: body})
	if err != nil || !s.active() {
		return nil
	}
	return s.reader.read(append(line, '\n'))
}

func (s *serviceInventory) owner(g *gateway, body []byte, login string) []byte {
	data := s.exchange("owner", body)
	if bytes.Equal(data, []byte(`{"collect":true}`)) {
		return s.collect(g, login)
	}
	if bytes.Equal(bytes.TrimSpace(body), []byte(`"workspace"`)) {
		var w struct {
			Discovery map[string]any `json:"discovery"`
		}
		var root map[string]json.RawMessage
		if json.Unmarshal(data, &w) == nil && w.Discovery != nil && json.Unmarshal(data, &root) == nil {
			s.state.Lock()
			w.Discovery["unavailable"] = s.failed
			s.state.Unlock()
			w.Discovery["automatic"] = s.auto
			root["discovery"], _ = json.Marshal(w.Discovery)
			data, _ = json.Marshal(root)
		}
	}
	return data
}

func (s *serviceInventory) collect(g *gateway, login string) (out []byte) {
	if !s.collecting.TryLock() {
		return []byte(`{"error":"inventory_busy"}`)
	}
	defer s.collecting.Unlock()
	unavailable := []byte(`{"error":"inventory_unavailable"}`)
	defer func() {
		var result struct{ Error string }
		s.state.Lock()
		defer s.state.Unlock()
		s.failed = json.Unmarshal(out, &result) != nil || result.Error != ""
	}()
	allowed := func() bool { return s.active() && (login == "" || g.sessions.valid(login, time.Now())) }
	if !allowed() {
		return unavailable
	}
	ctx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
	defer cancel()
	payload, _ := json.Marshal(map[string]string{"node": s.node})
	req, err := http.NewRequestWithContext(ctx, "POST", g.backend+"/api/services", bytes.NewReader(payload))
	if err != nil {
		return unavailable
	}
	req.Header.Set("Content-Type", "application/json")
	req.Header.Set("Origin", g.backend)
	req.Header.Set("Authorization", "Bearer "+g.secret)
	res, err := g.client.Do(req)
	if err != nil {
		return unavailable
	}
	defer res.Body.Close()
	if res.StatusCode != 200 {
		return unavailable
	}
	raw, err := io.ReadAll(io.LimitReader(res.Body, 264193))
	if err != nil || len(raw) > 264192 || !allowed() {
		return unavailable
	}
	return s.exchange("receipt", raw)
}
