package main

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"io"
	"net/http"
	"os"
	"strconv"
	"sync"
	"time"
)

// An owner-selected grant. Only enrollment determines transport, collector
// and sources. The shared schedule is also used by single-device trials.
type scheduleState struct {
	state   sync.Mutex
	path    string
	book    scheduleBook
	members []*serviceInventory
}
type serviceInventory struct {
	node       string
	until      int64
	auto       bool
	reader     cognitionReader
	collecting sync.Mutex
	*scheduleState
	key    string
	fleet  *serviceFleet
	peer   *servicePeer
	wake   chan struct{}
	events bool
}

func (g *gateway) enableServices() error {
	node := os.Getenv("CP_SERVICE_NODE")
	if node == "" {
		return g.enableFleet("/opt/clusterpilot-web", "/var/lib/clusterpilot-web/inventory-26")
	}
	profile := os.Getenv("CP_SERVICE_PROFILE")
	until, err := strconv.ParseInt(os.Getenv("CP_SERVICE_UNTIL"), 10, 64)
	if err != nil || !eventName.MatchString(node) || !eventName.MatchString(profile) || profile == "sample" || until > time.Now().Unix()+7*86400 {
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
	s.events = s.auto && os.Getenv("CP_SERVICE_EVENTS") == "1"
	if err := s.openSchedule("/var/lib/clusterpilot-web/service-schedule.json", profile, time.Now().Unix()); err != nil {
		return err
	}
	if s.events {
		if err := s.listenChanges(eventSocket); err != nil {
			return err
		}
	}
	g.services = s
	go s.loop(g)
	return nil
}

func (s *serviceInventory) active() bool { return time.Now().Unix() < s.until }

func (s *serviceInventory) exchange(kind string, body json.RawMessage) []byte {
	line, err := json.Marshal(map[string]json.RawMessage{kind: body})
	if err != nil || !s.active() {
		return nil
	}
	reader := &s.reader
	if s.fleet != nil {
		reader = &s.fleet.reader
	}
	return reader.read(append(line, '\n'))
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
			view := s.view()
			plan := view.Defaults
			if view.Override != nil {
				plan = *view.Override
			}
			if !plan.Ask {
				w.Discovery["asking"] = []int{}
			}
			w.Discovery["unavailable"] = view.Last != nil && view.Last.Outcome == "failed"
			w.Discovery["schedule"] = view
			w.Discovery["automatic"] = s.auto && plan.Minutes != 0
			root["discovery"], _ = json.Marshal(w.Discovery)
			data, _ = json.Marshal(root)
		}
	}
	return data
}

func (s *serviceInventory) collect(g *gateway, login string) (out []byte) {
	if !g.sessions.valid(login, time.Now()) {
		return []byte(`{"error":"denied"}`)
	}
	if !s.collecting.TryLock() {
		return []byte(`{"error":"inventory_busy"}`)
	}
	defer s.collecting.Unlock()
	return s.readSummary(g, login, "manual")
}

func (s *serviceInventory) readSummary(g *gateway, login, reason string) (out []byte) {
	unavailable := []byte(`{"error":"inventory_unavailable"}`)
	defer func() { s.finish(reason, out, time.Now().Unix()) }()
	allowed := func() bool {
		if !s.active() {
			return false
		}
		if reason == "manual" {
			return g.sessions.valid(login, time.Now())
		}
		return s.auto && (reason == "schedule" || reason == "change" && s.events)
	}
	if !allowed() {
		return unavailable
	}
	if s.peer != nil {
		receipt := s.peer.fetch(s.until, allowed)
		if receipt == nil || !allowed() {
			return unavailable
		}
		reply := s.exchange("receipt", receipt)
		if reply == nil || !s.active() {
			return unavailable
		}
		var res struct {
			Task  string
			Error string
		}
		if json.Unmarshal(reply, &res) != nil || res.Error != "" || !eventID.MatchString(res.Task) {
			return unavailable
		}
		return reply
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
