package main

import (
	"encoding/json"
	"fmt"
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

func localDay(day, hour, minute int) int64 {
	// 2026-12-21 is a Monday.
	return time.Date(2026, 12, day, hour, minute, 0, 0, scheduleZone).Unix()
}

func testSchedule(t *testing.T, path string, auto bool, now int64) *serviceInventory {
	t.Helper()
	s := &serviceInventory{node: "C", auto: auto, events: auto, until: now + 7*86400}
	if err := s.openSchedule(path, "trial", now); err != nil {
		t.Fatal(err)
	}
	return s
}

func TestCheckIntervals(t *testing.T) {
	for _, v := range []struct {
		minutes, weekday int
		now, next        int64
	}{
		{1440, 1, localDay(21, 3, 59), localDay(21, 4, 0)},
		{1440, 1, localDay(21, 4, 0), localDay(22, 4, 0)},
		{720, 1, localDay(21, 4, 1), localDay(21, 16, 0)},
		{720, 1, localDay(21, 16, 0), localDay(22, 4, 0)},
		{360, 1, localDay(21, 10, 1), localDay(21, 16, 0)},
		{60, 1, localDay(21, 23, 59), localDay(22, 0, 0)},
		{37, 1, localDay(21, 1, 0), localDay(21, 1, 32)},
		{10080, 7, localDay(21, 2, 0), localDay(27, 4, 0)},
		{10080, 1, localDay(27, 5, 0), localDay(28, 4, 0)},
		{10080, 1, localDay(21, 5, 0), localDay(28, 4, 0)},
		{0, 1, localDay(21, 5, 0), 0},
	} {
		p := defaultPlan
		p.Minutes = v.minutes
		p.Weekday = v.weekday
		if got := p.first(v.now); got != v.next {
			t.Fatalf("%+v got %v want %v", v, got, v.next)
		}
	}
	for i := 1; i <= weekMinutes; i++ {
		p := defaultPlan
		p.Minutes = i
		for _, at := range []int64{localDay(21, 0, 1), localDay(21, 4, 2), localDay(27, 23, 59)} {
			next := p.first(at)
			if next <= at || next > at+int64(i*60) || p.advance(next, next) != next+int64(i*60) {
				t.Fatal("invalid interval", i)
			}
		}
	}
}

func TestReserveAndRestart(t *testing.T) {
	now := localDay(21, 2, 0)
	path := filepath.Join(t.TempDir(), "schedule.json")
	s := testSchedule(t, path, true, now)
	info, err := os.Stat(path)
	if err != nil || info.Mode().Perm() != 0600 || s.view().Next != localDay(21, 4, 0) || s.view().Last != nil {
		t.Fatal("unsafe initial state")
	}
	if source, err := s.claimDue(now); err != nil || source != "" {
		t.Fatal("startup read")
	}
	now = localDay(24, 11, 0)
	s = testSchedule(t, path, true, now)
	var count atomic.Int32
	var group sync.WaitGroup
	for range 12 {
		group.Add(1)
		go func() {
			defer group.Done()
			source, err := s.claimDue(now)
			if err != nil {
				t.Error(err)
			}
			if source == "schedule" {
				count.Add(1)
			}
		}()
	}
	group.Wait()
	if count.Load() != 1 || s.view().Next != localDay(25, 4, 0) {
		t.Fatal("overlap or unbounded catch-up")
	}
	s = testSchedule(t, path, true, now+1)
	if s.view().Last.Outcome != "interrupted" {
		t.Fatal("stuck after restart")
	}
	if source, err := s.claimDue(now + 1); err != nil || source != "" {
		t.Fatal("replayed after restart")
	}
	s.finish("schedule", nil, now)
	if s.view().Last.Outcome != "failed" || s.view().Next != localDay(25, 4, 0) {
		t.Fatal("retry after failure")
	}
	if source, err := s.claimDue(s.until); err != nil || source != "" {
		t.Fatal("expired call")
	}
}

func TestScheduleScopeAndChange(t *testing.T) {
	now := localDay(21, 2, 0)
	path := filepath.Join(t.TempDir(), "schedule.json")
	s := testSchedule(t, path, true, now)
	p := defaultPlan
	p.Minutes = 720
	p.At = "03:35"
	original := s.view().Version
	a, code := s.change(scheduleUpdate{original, "device", &p}, now)
	if code != 200 || a.Next != localDay(21, 3, 35) || a.Defaults != defaultPlan {
		t.Fatal("override", code, a)
	}
	if _, code = s.change(scheduleUpdate{original, "inherit", nil}, now); code != 409 {
		t.Fatal("lost update")
	}
	global := defaultPlan
	global.At = "05:05"
	a, code = s.change(scheduleUpdate{a.Version, "default", &global}, now)
	if code != 200 || a.Next != localDay(21, 3, 35) || *a.Override != p {
		t.Fatal("overwrote device")
	}
	other := &serviceInventory{node: "D", auto: true, until: s.until}
	if err := other.openSchedule(path, "second", now); err != nil || other.view().Next != localDay(21, 5, 5) {
		t.Fatal("inheritance")
	}
	s = testSchedule(t, path, true, now)
	if s.view().Next != a.Next {
		t.Fatal("lost schedule")
	}
	id := strings.Repeat("a", 32)
	if s.changed("D", "trial", id, now) || s.changed("C", "other", id, now) || s.changed("C", "trial", "bad", now) ||
		!s.changed("C", "trial", id, now) || s.changed("C", "trial", id, now+1) || !s.changed("C", "trial", strings.Repeat("b", 32), now+1) {
		t.Fatal("change scope")
	}
	s = testSchedule(t, path, true, now+2)
	if s.view().Next != now+5 || s.changed("C", "trial", id, now+3) {
		t.Fatal("duplicates after restart")
	}
	if reason, err := s.claimDue(now + 5); err != nil || reason != "change" || s.view().Next != a.Next {
		t.Fatal("event shifted regular read")
	}
	s.changed("C", "trial", strings.Repeat("c", 32), now+7)
	manual := defaultPlan
	manual.Minutes = 0
	a, code = s.change(scheduleUpdate{a.Version, "device", &manual}, now+8)
	if code != 200 || a.Next != 0 || s.changed("C", "trial", strings.Repeat("d", 32), now+9) {
		t.Fatal("manual event")
	}
	if reason, err := s.claimDue(now + 86400); err != nil || reason != "" {
		t.Fatal("scheduled manual")
	}
	a, code = s.change(scheduleUpdate{a.Version, "inherit", nil}, now+10)
	if code != 200 || a.Override != nil || a.Next != localDay(21, 5, 5) {
		t.Fatal("restore default")
	}
	s = testSchedule(t, path, false, now+11)
	if s.view().Next != 0 || s.view().Automatic || s.changed("C", "trial", id, now+12) {
		t.Fatal("unattended without grant")
	}
	if _, code = s.change(scheduleUpdate{s.view().Version, "device", &p}, now+13); code != 403 {
		t.Fatal("enlarged grant")
	}
}
func TestScheduleRequests(t *testing.T) {
	g := newGateway("", "")
	now := time.Now()
	login, err := g.sessions.exchange(g.sessions.issue(now), "local", false, signIn{}, now)
	if err != nil {
		t.Fatal(err)
	}
	call := func(body, cookie, from string, want int) scheduleView {
		t.Helper()
		r := httptest.NewRequest("POST", origin+schedulePath, strings.NewReader(body))
		r.URL.Scheme, r.URL.Host = "", ""
		r.Header.Set("Origin", from)
		r.Header.Set("Content-Type", "application/json")
		r.AddCookie(&http.Cookie{Name: sessionName, Value: cookie})
		w := httptest.NewRecorder()
		g.ServeHTTP(w, r)
		if w.Code != want {
			t.Fatalf("expected %d got %d %s", want, w.Code, w.Body.String())
		}
		var v scheduleView
		if want == 200 && json.Unmarshal(w.Body.Bytes(), &v) != nil {
			t.Fatal("bad view")
		}
		return v
	}
	call("{}", "", origin, 401)
	call("{}", login, "https://else.invalid", 403)
	call("{}", login, origin, 404)
	s := testSchedule(t, filepath.Join(t.TempDir(), "plan"), true, now.Unix())
	g.services = s
	v := call("{}", login, origin, 200)
	p := fmt.Sprintf(`{"version":%q,"scope":"device","plan":{"minutes":720,"at":"07:30","weekday":1,"afterChange":true,"ask":false}}`, v.Version)
	for _, bad := range []string{"", "null", "[]", "{}{}", `{"plan":null}`, `{"version":""}`, `{"node":"D"}`, p + strings.Repeat(" ", 2048),
		strings.Replace(p, "720", "-1", 1), strings.Replace(p, "720", "10081", 1),
		strings.Replace(p, "07:30", "24:00", 1), strings.Replace(p, `,"ask":false`, "", 1),
		strings.Replace(p, `"minutes":720`, `"minutes":null`, 1),
		strings.Replace(p, `"ask":false`, `"ask":false,"node":"D"`, 1)} {
		call(bad, login, origin, 400)
	}
	updated := call(p, login, origin, 200)
	if updated.Override == nil || updated.Override.Ask || updated.Override.Minutes != 720 || updated.Last != nil {
		t.Fatal("bad plan")
	}
	call(p, login, origin, 409)
	s.until = 1
	call("{}", login, origin, 404)
}
func TestChangeSignal(t *testing.T) {
	now := time.Now().Unix()
	// macOS Unix socket paths are short.
	dir, err := os.MkdirTemp("/tmp", "cp-notify-")
	if err != nil {
		t.Fatal(err)
	}
	defer os.RemoveAll(dir)
	s := testSchedule(t, filepath.Join(dir, "state"), true, now)
	s.until = now + 10
	path := filepath.Join(dir, "events")
	if err := s.listenChanges(path); err != nil {
		t.Fatal(err)
	}
	id := strings.Repeat("1", 32)
	if sendChange(path, "C", "trial", "failed", id) == nil || sendChange(path, "C", "trial", "removed", "invalid") == nil {
		t.Fatal("invalid completion")
	}
	for _, node := range []string{"D", "C"} {
		if err := sendChange(path, node, "trial", "deployed", id); err != nil {
			t.Fatal(err)
		}
	}
	select {
	case <-s.wake:
		if s.view().Next <= now || s.view().Next > now+7 {
			t.Fatal("missing event")
		}
	case <-time.After(2 * time.Second):
		t.Fatal("change listener did not wake scheduler")
	}
}

func TestOverlapDeadlineAndStorage(t *testing.T) {
	now := localDay(21, 3, 59)
	path := filepath.Join(t.TempDir(), "config")
	s := testSchedule(t, path, true, now)
	first := s.view().Next
	s.until = first
	if s.view().Next != 0 {
		t.Fatal("read at deadline")
	}
	s.until = first + 86401
	if !s.changed("C", "trial", strings.Repeat("3", 32), first-1) {
		t.Fatal("missed change")
	}
	if source, err := s.claimDue(first); err != nil || source != "change" {
		t.Fatal("missed combined check")
	}
	if source, err := s.claimDue(first + 5); err != nil || source != "" || s.view().Next != first+86400 {
		t.Fatal("duplicate read")
	}
	p := defaultPlan
	p.AfterChange = false
	v, code := s.change(scheduleUpdate{s.view().Version, "device", &p}, first+60)
	if code != 200 || s.changed("C", "trial", strings.Repeat("4", 32), first+80) {
		t.Fatal("ignored event choice")
	}
	s.path = filepath.Join(path, "missing")
	if _, code := s.change(scheduleUpdate{v.Version, "inherit", nil}, first+90); code != 503 || s.view().Override == nil {
		t.Fatal("failed write applied")
	}
	if _, err := s.claimDue(first + 86400); err == nil || s.view().Next != first+86400 {
		t.Fatal("read without reservation")
	}
	if err := os.WriteFile(path, []byte(`{"revision":1,"defaults":{"minutes":15},"devices":{}}`), 0600); err != nil {
		t.Fatal(err)
	}
	if err := s.openSchedule(path, "trial", now); err == nil {
		t.Fatal("replaced corrupt schedule with defaults")
	}
}
