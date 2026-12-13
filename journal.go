package main

import (
	"bufio"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os"
	"sync"
	"syscall"
	"time"
)

type event struct {
	Roster       *rosterReceipt   `json:"device_roster,omitempty"`
	Window       *windowReport    `json:"read_window,omitempty"`
	DeadlineMS   int64            `json:"deadline_ms,omitempty"`
	Project      string           `json:"project,omitempty"`
	Revision     *projectRevision `json:"revision,omitempty"`
	Source       string           `json:"source,omitempty"`
	RequestID    string           `json:"request_id,omitempty"`
	At           time.Time        `json:"at"`
	Agent        string           `json:"agent,omitempty"`
	Node         string           `json:"node,omitempty"`
	Action       string           `json:"action,omitempty"`
	Hostname     string           `json:"hostname,omitempty"`
	Resources    *capacity        `json:"resources,omitempty"`
	SampledAt    *time.Time       `json:"sampled_at,omitempty"`
	LastSuccess  *time.Time       `json:"last_success_at,omitempty"`
	Result       string           `json:"result"`
	FailurePhase string           `json:"failure_phase,omitempty"`
}

// Empty agent is reserved for the owner-only inventory summary.
type historyKey struct{ source, agent, node, action string }

func (e event) historyKey() historyKey {
	// Records predating peer calls came from the original A hostname service.
	if e.Source == "" {
		e.Source = "A"
		if e.Action == "" {
			e.Action = "hostname"
		}
	}
	if e.Action == projectAction {
		e.Action += "/" + e.Project
	}
	return historyKey{e.Source, e.Agent, e.Node, e.Action}
}

type journal struct {
	*os.File
	mu       sync.Mutex
	last     map[historyKey]time.Time
	latest   map[historyKey]event
	windows  map[windowScope]windowReport
	projects map[historyKey]*projectHistory
	failed   error
}

func openJournal(path string) (*journal, error) {
	file, err := os.OpenFile(path, os.O_CREATE|os.O_RDWR|os.O_APPEND, 0600)
	if err != nil {
		return nil, err
	}
	audit := &journal{File: file, last: make(map[historyKey]time.Time), latest: make(map[historyKey]event)}
	if err := syscall.Flock(int(file.Fd()), syscall.LOCK_EX|syscall.LOCK_NB); err != nil {
		file.Close()
		return nil, fmt.Errorf("lock audit journal: %w", err)
	}
	if err := audit.restore(); err != nil {
		file.Close()
		return nil, fmt.Errorf("read audit journal: %w", err)
	}
	return audit, nil
}

func (j *journal) restore() error {
	reader := bufio.NewReader(j.File)
	var complete int64
	for {
		line, err := reader.ReadBytes('\n')
		if errors.Is(err, io.EOF) {
			if len(line) == 0 {
				return nil
			}
			// A record is committed only after the newline has been written.
			return j.Truncate(complete)
		}
		if err != nil {
			return err
		}
		var entry event
		if err := json.Unmarshal(line, &entry); err != nil {
			return err
		}
		complete += int64(len(line))
		j.remember(entry)
	}
}

func (j *journal) remember(entry event) {
	if entry.Action == "read_window" && entry.Window != nil {
		if j.windows == nil {
			j.windows = make(map[windowScope]windowReport)
		}
		j.windows[entry.Window.Scope] = *entry.Window
		return
	}
	if entry.Node == "" || entry.Agent == "" {
		return
	}
	key := entry.historyKey()
	if entry.Action == projectAction {
		j.rememberProject(key, entry)
		return
	}
	summary := key
	summary.agent = ""
	switch entry.Result {
	case "ok", "unreachable", "request_expired", "node_identity_error", "service_identity_error", "node_error":
		j.latest[summary] = entry
	}
	if key.action == "resources" {
		j.latest[key] = entry
	}
	if entry.Result == "ok" && entry.SampledAt != nil {
		for _, k := range []historyKey{key, summary} {
			if entry.SampledAt.After(j.last[k]) {
				j.last[k] = *entry.SampledAt
			}
		}
	}
}

func (j *journal) record(entry *event) error {
	j.mu.Lock()
	defer j.mu.Unlock()
	if j.failed != nil {
		return j.failed
	}
	if last := j.last[entry.historyKey()]; entry.Agent != "" && (entry.Result == "unreachable" || entry.Result == "request_expired" || (entry.Action == projectAction && entry.Result != "forbidden" && entry.Result != "ok")) && !last.IsZero() {
		entry.LastSuccess = &last
	}
	entry.At = time.Now().UTC()
	data, err := json.Marshal(entry)
	if err != nil {
		return err
	}
	before, err := j.Seek(0, io.SeekEnd)
	if err != nil {
		return err
	}
	if _, err = j.Write(append(data, '\n')); err == nil {
		err = j.Sync()
	}
	if err != nil {
		if rollback := j.Truncate(before); rollback != nil {
			j.failed = errors.Join(err, rollback)
			return j.failed
		}
		return err
	}
	j.remember(*entry)
	return nil
}
