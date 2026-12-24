package main

import (
	"bytes"
	"encoding/json"
	"errors"
	"io"
	"log"
	"maps"
	"net/http"
	"os"
	"slices"
	"strconv"
	"time"
)

// An owner preference can narrow an enrollment. It cannot enlarge the
// operator's device, sources, permission to run unattended, or deadline.
const schedulePath = "/api/services/schedule"
const weekMinutes = 7 * 24 * 60

var scheduleZone = time.FixedZone("UTC+08:00", 8*3600)
var defaultPlan = servicePlan{Minutes: 1440, At: "04:00", Weekday: 1, AfterChange: true, Ask: true}

type servicePlan struct {
	Minutes     int    `json:"minutes"` // 0 disables both background triggers
	At          string `json:"at"`
	Weekday     int    `json:"weekday"` // 1 Monday ... 7 Sunday, weekly only
	AfterChange bool   `json:"afterChange"`
	Ask         bool   `json:"ask"`
}

// Missing minutes would silently select manual mode. Missing switches must
// not silently turn off notifications. Require the complete plan on disk too.
func (p *servicePlan) UnmarshalJSON(data []byte) error {
	type plan servicePlan
	var fields map[string]any
	var v plan
	if json.Unmarshal(data, &fields) != nil || len(fields) != 5 ||
		fields["minutes"] == nil || fields["at"] == nil || fields["weekday"] == nil ||
		fields["afterChange"] == nil || fields["ask"] == nil || json.Unmarshal(data, &v) != nil {
		return errors.New("incomplete inventory schedule")
	}
	*p = servicePlan(v)
	return nil
}

func (p servicePlan) valid() bool {
	v, err := time.Parse("15:04", p.At)
	return err == nil && v.Format("15:04") == p.At && p.Weekday >= 1 && p.Weekday <= 7 && p.Minutes >= 0 && p.Minutes <= weekMinutes
}

// A single fixed civil timezone makes restart and remote browser behaviour
// independent of the timezone of the machine running the gateway.
func (p servicePlan) first(now int64) int64 {
	if p.Minutes == 0 {
		return 0
	}
	t := time.Unix(now, 0).In(scheduleZone)
	clock, _ := time.Parse("15:04", p.At)
	start := time.Date(t.Year(), t.Month(), t.Day(), clock.Hour(), clock.Minute(), 0, 0, scheduleZone)
	if p.Minutes == weekMinutes {
		start = start.AddDate(0, 0, (p.Weekday-int(t.Weekday())+7)%7)
	} else if start.After(t) {
		// Today's clock is the anchor even for non-divisors such as 37
		// minutes. Step back by whole periods, never reset at midnight.
		period := time.Duration(p.Minutes) * time.Minute
		start = start.Add(-((start.Sub(t) / period) + 1) * period)
	}
	return p.advance(start.Unix(), now)
}
func (p servicePlan) advance(due, now int64) int64 {
	if p.Minutes == 0 {
		return 0
	}
	if due > now {
		return due
	}
	step := int64(p.Minutes) * 60
	return due + ((now-due)/step+1)*step
}

type serviceAttempt struct {
	At      int64  `json:"at"`
	Source  string `json:"source"`
	Outcome string `json:"outcome"`
	Request string `json:"request,omitempty"`
}
type scheduledDevice struct {
	Override *servicePlan    `json:"override,omitempty"`
	Next     int64           `json:"next"`
	Pending  int64           `json:"pending,omitempty"`
	Recent   []string        `json:"recent,omitempty"`
	Last     *serviceAttempt `json:"last,omitempty"`
}
type scheduleBook struct {
	Revision uint64                     `json:"revision"`
	Defaults servicePlan                `json:"defaults"`
	Devices  map[string]scheduledDevice `json:"devices"`
}
type scheduleView struct {
	Minimum   int             `json:"minimum,omitempty"`
	Node      string          `json:"node"`
	Version   string          `json:"version"`
	Until     int64           `json:"until"`
	Automatic bool            `json:"automatic"`
	Events    bool            `json:"events"`
	Defaults  servicePlan     `json:"defaults"`
	Override  *servicePlan    `json:"override,omitempty"`
	Next      int64           `json:"next"`
	Last      *serviceAttempt `json:"last,omitempty"`
}

func (b scheduleBook) plan(key string) servicePlan {
	if p := b.Devices[key].Override; p != nil {
		return *p
	}
	return b.Defaults
}
func (s *serviceInventory) plan(b scheduleBook) servicePlan {
	p := b.plan(s.key)
	if !s.auto {
		p.Minutes = 0
	}
	return p
}

func (s *serviceInventory) openSchedule(path, profile string, now int64) error {
	if s.scheduleState == nil {
		s.scheduleState = &scheduleState{}
	}
	s.path, s.key, s.wake = path, s.node+"/"+profile, make(chan struct{}, 1)
	book := scheduleBook{Revision: 1, Defaults: defaultPlan, Devices: map[string]scheduledDevice{}}
	raw, err := os.ReadFile(path)
	if err == nil {
		book = scheduleBook{}
		if len(raw) > 1<<20 || json.Unmarshal(raw, &book) != nil || book.Revision == 0 || !book.Defaults.valid() || book.Devices == nil {
			return errors.New("invalid inventory schedule")
		}
		for _, d := range book.Devices {
			if d.Override != nil && !d.Override.valid() || d.Next < 0 || d.Pending < 0 || len(d.Recent) > 32 {
				return errors.New("invalid device schedule")
			}
		}
	} else if !errors.Is(err, os.ErrNotExist) {
		return err
	}
	d := book.Devices[s.key]
	if d.Last != nil && d.Last.Outcome == "started" {
		d.Last.Outcome = "interrupted"
	}
	if s.fleet != nil {
		// This enrollment covers manual or at most daily checks.
		if err != nil {
			book.Defaults.AfterChange = false
		}
		for _, plan := range []servicePlan{book.Defaults, book.plan(s.key)} {
			if plan.Minutes > 0 && plan.Minutes < 1440 || plan.AfterChange {
				return errors.New("inventory plan exceeds enrollment")
			}
		}
	}
	p := s.plan(book)
	if p.Minutes == 0 {
		d.Next = 0
	} else if d.Next == 0 {
		d.Next = p.first(now)
	}
	if p.Minutes == 0 || !p.AfterChange || !s.events {
		d.Pending = 0
	}
	return s.saveLocked(book, d)
}

func (s *serviceInventory) saveLocked(b scheduleBook, d scheduledDevice) error {
	b.Devices = maps.Clone(b.Devices)
	b.Devices[s.key] = d
	data, err := json.Marshal(b)
	if err != nil || len(data) > 1<<20 {
		return errors.New("invalid service settings")
	}
	if err = writePrivate(s.path, data); err != nil {
		return err
	}
	s.book = b
	return nil
}
func (s *serviceInventory) viewLocked() scheduleView {
	b := s.book
	d := b.Devices[s.key]
	next := d.Next
	if d.Pending != 0 && (next == 0 || d.Pending < next) {
		next = d.Pending
	}
	if next >= s.until {
		next = 0
	}
	minimum := 0
	if s.fleet != nil {
		minimum = 1440
	}
	return scheduleView{Minimum: minimum, Node: s.node, Version: s.key + "/" + strconv.FormatUint(b.Revision, 10), Until: s.until,
		Automatic: s.auto, Events: s.events, Defaults: b.Defaults, Override: d.Override, Next: next, Last: d.Last}
}
func (s *serviceInventory) view() scheduleView {
	s.state.Lock()
	defer s.state.Unlock()
	return s.viewLocked()
}
func (s *serviceInventory) signal() {
	select {
	case s.wake <- struct{}{}:
	default:
	}
}

type scheduleUpdate struct {
	Version string       `json:"version"`
	Scope   string       `json:"scope"`
	Plan    *servicePlan `json:"plan,omitempty"`
}

func (s *serviceInventory) change(u scheduleUpdate, now int64) (scheduleView, int) {
	s.state.Lock()
	defer s.state.Unlock()
	if !s.fleet.ready() {
		return scheduleView{}, 503
	}
	if now >= s.until || u.Version != s.viewLocked().Version {
		return scheduleView{}, 409
	}
	if u.Scope == "inherit" && u.Plan != nil || u.Scope != "inherit" && (u.Plan == nil || !u.Plan.valid()) {
		return scheduleView{}, 400
	}
	if s.fleet != nil && u.Plan != nil && (u.Plan.Minutes > 0 && u.Plan.Minutes < 1440 || u.Plan.AfterChange) {
		return scheduleView{}, 403
	}
	if !s.auto && u.Scope != "inherit" && (u.Scope != "device" || u.Plan.Minutes != 0) {
		return scheduleView{}, 403
	}
	b := s.book
	d := b.Devices[s.key]
	switch u.Scope {
	case "default":
		b.Defaults = *u.Plan
		b.Devices = maps.Clone(b.Devices)
		for id, other := range b.Devices {
			if id != s.key && other.Override == nil {
				if s.fleet != nil {
					if s.book.Defaults.Minutes != b.Defaults.Minutes || s.book.Defaults.At != b.Defaults.At || s.book.Defaults.Weekday != b.Defaults.Weekday {
						other.Next = b.Defaults.first(now)
					}
				} else {
					other.Next = 0
				}
				other.Pending = 0
				b.Devices[id] = other
			}
		}
	case "device":
		d.Override = u.Plan
	case "inherit":
		d.Override = nil
	default:
		return scheduleView{}, 400
	}
	before := s.plan(s.book)
	p := b.Defaults
	if d.Override != nil {
		p = *d.Override
	}
	if !s.auto {
		p.Minutes = 0
	}
	if p.Minutes != before.Minutes || p.At != before.At || p.Weekday != before.Weekday {
		d.Next = p.first(now)
	}
	if p.Minutes == 0 || !p.AfterChange {
		d.Pending = 0
	}
	b.Revision++
	if s.saveLocked(b, d) != nil {
		return scheduleView{}, 503
	}
	s.signal()
	if u.Scope == "default" {
		for _, member := range s.members {
			member.signal()
		}
	}
	return s.viewLocked(), 200
}
func (g *gateway) serveSchedule(w http.ResponseWriter, r *http.Request, login string) {
	if !g.sessions.valid(login, time.Now()) {
		reply(w, 401, "登录已到期，请重新登录。")
		return
	}
	s := g.services
	var u struct {
		scheduleUpdate
		Node string `json:"node,omitempty"`
	}
	raw, err := io.ReadAll(http.MaxBytesReader(w, r.Body, 2048))
	raw = bytes.TrimSpace(raw)
	dec := json.NewDecoder(bytes.NewReader(raw))
	dec.DisallowUnknownFields()
	if err != nil || !json.Valid(raw) || dec.Decode(&u) != nil || raw[0] != '{' {
		reply(w, 400, "自检设置格式无效。")
		return
	}
	if !g.sessions.valid(login, time.Now()) {
		reply(w, 401, "请重新登录。")
		return
	}
	if g.fleet != nil {
		s = g.fleet.byNode[u.Node]
	} else if u.Node != "" {
		reply(w, 400, "请使用当前设备的设置。")
		return
	}
	if s == nil || !s.active() {
		reply(w, 404, "没有已授权的服务自检设备。")
		return
	}
	view := s.view()
	var keys map[string]json.RawMessage
	if json.Unmarshal(raw, &keys) != nil {
		reply(w, 400, "自检设置格式无效。")
		return
	}
	delete(keys, "node")
	if len(keys) != 0 {
		if u.Version == "" || u.Scope == "" {
			reply(w, 400, "自检设置缺少版本或范围。")
			return
		}
		var code int
		view, code = s.change(u.scheduleUpdate, time.Now().Unix())
		if code != 200 {
			reply(w, code, map[int]string{400: "请核对自检间隔和时间。", 403: "所选间隔或触发方式不在这台设备的自检授权内。", 409: "设置已变更或授权已到期，请重新打开。", 503: "设置未保存，请检查存储状态。"}[code])
			return
		}
	}
	w.Header().Set("Content-Type", "application/json; charset=utf-8")
	_ = json.NewEncoder(w).Encode(view)
}

// Advance before I/O. A restart or a missed day leads to at most one read,
// and failures never create a rapid retry loop.
func (s *serviceInventory) claimDue(now int64) (string, error) {
	s.state.Lock()
	defer s.state.Unlock()
	p, d := s.plan(s.book), s.book.Devices[s.key]
	if p.Minutes == 0 || now >= s.until {
		return "", nil
	}
	reason := ""
	if d.Next != 0 && d.Next <= now {
		reason = "schedule"
		d.Next = p.advance(d.Next, now)
	}
	// A regular read started after a change also covers that change, even
	// when its five-second grouping window has not yet elapsed.
	if d.Pending != 0 && (d.Pending <= now || reason == "schedule") && s.events && p.AfterChange {
		reason = "change"
		d.Pending = 0
	}
	if reason == "" {
		return "", nil
	}
	if !s.fleet.ready() {
		return "", errors.New("inventory upgrade awaiting confirmation")
	}
	d.Last = &serviceAttempt{At: now, Source: reason, Outcome: "started"}
	return reason, s.saveLocked(s.book, d)
}

func (s *serviceInventory) finish(reason string, result []byte, now int64) {
	var sample struct {
		Error             string
		Task              string
		Changed, Complete bool
	}
	outcome := "failed"
	if json.Unmarshal(result, &sample) == nil && sample.Error == "" && eventID.MatchString(sample.Task) {
		switch {
		case !sample.Complete:
			outcome = "partial"
		case sample.Changed:
			outcome = "changed"
		default:
			outcome = "unchanged"
		}
	}
	s.state.Lock()
	defer s.state.Unlock()
	d := s.book.Devices[s.key]
	d.Last = &serviceAttempt{At: now, Source: reason, Outcome: outcome, Request: sample.Task}
	if s.saveLocked(s.book, d) != nil {
		s.book.Devices[s.key] = d
		log.Print("could not persist service check status")
	}
}

func (s *serviceInventory) loop(g *gateway) {
	defer func() {
		if s.fleet != nil {
			return
		}
		s.reader.mu.Lock()
		defer s.reader.mu.Unlock()
		s.reader.stop()
	}()
	for s.active() {
		next := s.view().Next
		if next == 0 {
			next = s.until
		}
		delay := time.Until(time.Unix(next, 0))
		if delay <= 0 {
			if s.collecting.TryLock() {
				reason, err := s.claimDue(time.Now().Unix())
				if err == nil && reason != "" {
					s.readSummary(g, "", reason)
				}
				s.collecting.Unlock()
				if err == nil {
					continue
				}
				log.Print("could not reserve inventory check")
				delay = time.Minute
			} else {
				delay = time.Second
			}
		}
		timer := time.NewTimer(delay)
		select {
		case <-s.wake:
			timer.Stop()
		case <-timer.C:
		}
	}
}

// Repeated completion notices do not generate repeated device calls. Events
// never carry service names, inventory data, graph mutations, or commands.
func (s *serviceInventory) changed(node, profile, id string, now int64) bool {
	s.state.Lock()
	defer s.state.Unlock()
	p, d := s.plan(s.book), s.book.Devices[s.key]
	if !s.events || now >= s.until || !p.AfterChange || p.Minutes == 0 || node+"/"+profile != s.key ||
		!eventID.MatchString(id) || slices.Contains(d.Recent, id) {
		return false
	}
	d.Recent = append(slices.Clone(d.Recent), id)
	if len(d.Recent) > 32 {
		d.Recent = d.Recent[1:]
	}
	if d.Pending == 0 {
		d.Pending = now + 5
	}
	if s.saveLocked(s.book, d) != nil {
		return false
	}
	s.signal()
	return true
}
