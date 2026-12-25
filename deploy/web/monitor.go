package main

import (
	"context"
	"crypto/subtle"
	"encoding/json"
	"errors"
	"fmt"
	"log"
	"net"
	"net/http"
	"sync"
	"syscall"
	"time"
)

type observation string

const (
	up      observation = "up"
	down    observation = "down"
	unknown observation = "unknown"
)

type question struct {
	Round   string `json:"round"`
	Primary string `json:"primary"`
	URL     string `json:"url"`
}
type answer struct {
	Question question    `json:"question"`
	State    observation `json:"state"`
}

func machineRequest(r *http.Request, secret string) bool {
	return r.TLS != nil && r.Method == "POST" && r.URL.RawQuery == "" && !r.URL.ForceQuery && r.URL.RawPath == "" && !r.URL.IsAbs() &&
		len(r.Header.Values("Cookie")) == 0 && len(r.Header.Values("Origin")) == 0 && len(r.Header.Values("Authorization")) == 1 &&
		r.Header.Get("Content-Encoding") == "" && len(secret) == 64 && subtle.ConstantTimeCompare([]byte(r.Header.Get("Authorization")), []byte("Bearer "+secret)) == 1
}

// Verify the reader itself: a working proxy or login screen alone is not
// sufficient evidence that this primary can serve its owner's workspace.
func (g *gateway) health(w http.ResponseWriter, r *http.Request) {
	id := r.Header.Get("X-CP-Probe")
	if !machineRequest(r, g.backup.Health) || !eventID.MatchString(id) {
		http.NotFound(w, r)
		return
	}
	w.Header().Set("X-CP-Probe", id)
	w.Header().Set("X-CP-Primary", g.backup.Primary)
	if !g.fleet.ready() {
		w.WriteHeader(http.StatusConflict)
		return
	}
	var v struct{ Inventories []json.RawMessage }
	if json.Unmarshal(g.fleet.exchangeOwner([]byte(`"workspace"`)), &v) != nil || len(v.Inventories) == 0 {
		w.WriteHeader(http.StatusServiceUnavailable)
		return
	}
	w.WriteHeader(http.StatusNoContent)
}

func (p recoveryPeer) probe(ctx context.Context, c *http.Client) observation {
	ctx, cancel := context.WithTimeout(ctx, 8*time.Second)
	defer cancel()
	id := fmt.Sprintf("%x", randomBytes(16))
	req, err := http.NewRequestWithContext(ctx, "POST", p.URL+recoveryAPI+"health", nil)
	if err != nil {
		return unknown
	}
	req.Header.Set("X-CP-Probe", id)
	req.Header.Set("Authorization", "Bearer "+p.Secret)
	res, err := c.Do(req)
	if err != nil {
		var dns *net.DNSError
		var link net.Error
		// Refused connections and timeouts are failed attempts. DNS, TLS,
		// redirects, identity mismatches and bad credentials are inconclusive.
		if !errors.As(err, &dns) && (errors.Is(err, syscall.ECONNREFUSED) || errors.As(err, &link) && link.Timeout()) {
			return down
		}
		return unknown
	}
	defer res.Body.Close()
	if res.Header.Get("X-CP-Probe") != id || res.Header.Get("X-CP-Primary") != p.Name {
		return unknown
	}
	switch res.StatusCode {
	case 204:
		return up
	case 503:
		return down
	default:
		return unknown
	}
}

func (p recoveryPeer) ask(ctx context.Context, c *http.Client, q question) observation {
	data, _ := json.Marshal(q)
	var a answer
	if p.post(ctx, c, "observe", data, &a) != nil || a.Question != q || a.State != up && a.State != down {
		return unknown
	}
	return a.State
}

type healthReport struct {
	Checked  int64                  `json:"checked"`
	State    string                 `json:"state"`
	Local    observation            `json:"local"`
	Votes    map[string]observation `json:"votes,omitempty"`
	Snapshot int64                  `json:"snapshot,omitempty"`
}

func (s *rescue) monitor(ctx context.Context) {
	ticker := time.NewTicker(time.Minute)
	defer ticker.Stop()
	for {
		s.check()
		select {
		case <-ctx.Done():
			return
		case <-ticker.C:
		}
	}
}

func (s *rescue) check() {
	s.poll.Lock()
	defer s.poll.Unlock()
	local := s.Primary.probe(context.Background(), s.client)
	report := healthReport{Checked: time.Now().Unix(), Local: local, State: "unknown"}
	if local != down {
		s.failures = 0
	} else {
		s.failures++
	}
	if local == up {
		report.State = "healthy"
	}
	if local == down {
		report.State = "checking"
	}
	if s.failures >= 2 {
		// No cached votes and no denominator changes when a participant
		// fails to reply. A late answer cannot move into the next round.
		ctx, cancel := context.WithTimeout(context.Background(), 12*time.Second)
		defer cancel()
		q := question{fmt.Sprintf("%x", randomBytes(16)), s.Primary.Name, s.Primary.URL}
		results := make([]observation, len(s.Witnesses))
		var wg sync.WaitGroup
		for i, w := range s.Witnesses {
			wg.Go(func() { results[i] = w.ask(ctx, s.client, q) })
		}
		wg.Wait()
		report.Votes = map[string]observation{}
		unanimous := len(results) > 0
		report.State = "unknown"
		for i, result := range results {
			report.Votes[s.Witnesses[i].Name] = result
			if result != down {
				unanimous = false
			}
			if result == up {
				report.State = "partition"
			}
		}
		if unanimous {
			report.Local = s.Primary.probe(context.Background(), s.client)
			switch report.Local {
			case down:
				report.State = "outage"
			case up:
				report.State = "healthy"
				s.failures = 0
			default:
				s.failures = 0
			}
		}
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	if report.State == "healthy" && s.active != nil {
		s.active.close()
		s.active = nil
	}
	if report.State == "outage" && s.active == nil {
		s.files.Lock()
		copy, err := s.vault.latest()
		s.files.Unlock()
		if err != nil {
			report.State = "unavailable"
		} else {
			s.active = copy
		}
	}
	if s.active != nil {
		report.Snapshot = s.active.at
	}
	if s.report.State != report.State {
		log.Printf("primary=%s standby=%s state=%s snapshot=%d votes=%v", s.Primary.Name, s.Name, report.State, report.Snapshot, report.Votes)
	}
	s.report = report
}
