package main

import (
	"bytes"
	"encoding/json"
	"errors"
	"maps"
	"os"
	"regexp"
	"strings"
	"sync"
	"time"
	"unicode"
	"unicode/utf8"
)

// Owner annotations stay outside the collected facts and external assistant grants.
type profileStore struct {
	mu              sync.Mutex
	path, workspace string
	cached          json.RawMessage
}
type profileVersion struct {
	Fields  map[string]string `json:"fields"`
	Source  string            `json:"source"`
	Updated int64             `json:"updated"`
	Version int               `json:"version"`
}
type profileRequest struct {
	ID      uint32            `json:"id"`
	At      json.RawMessage   `json:"at"`
	Version int               `json:"version"`
	Source  string            `json:"source"`
	Fields  map[string]string `json:"fields"`
}

var pricePattern = regexp.MustCompile(`^(0|[1-9][0-9]{0,8})(\.[0-9]{1,2})?$`)

func validFields(m map[string]string) bool {
	if len(m) > 32 {
		return false
	}
	for k, v := range m {
		if k == "信息来源" || k == "" || v == "" || strings.TrimSpace(k) != k || strings.TrimSpace(v) != v || utf8.RuneCountInString(k) > 32 || utf8.RuneCountInString(v) > 500 || strings.IndexFunc(k+v, unicode.IsControl) >= 0 {
			return false
		}
		switch k {
		case "到期日期", "购买日期":
			if _, err := time.Parse(time.DateOnly, v); err != nil || v < "1900-01-01" {
				return false
			}
		case "续费金额":
			if !pricePattern.MatchString(v) {
				return false
			}
		case "币种":
			if v != "CNY" && v != "USD" && v != "EUR" && v != "HKD" && v != "JPY" {
				return false
			}
		case "计费周期":
			if v != "月" && v != "季" && v != "半年" && v != "年" && v != "一次性" {
				return false
			}
		case "自动续费":
			if v != "开启" && v != "关闭" {
				return false
			}
		}
	}
	if m["购买日期"] != "" && m["到期日期"] != "" && m["购买日期"] > m["到期日期"] {
		return false
	}
	if m["续费金额"] == "" {
		return m["币种"] == "" && m["计费周期"] == ""
	}
	return m["币种"] != "" && m["计费周期"] != ""
}

func (p *profileStore) load() (map[uint32][]profileVersion, error) {
	book := map[uint32][]profileVersion{}
	raw, err := os.ReadFile(p.path)
	if errors.Is(err, os.ErrNotExist) {
		return book, nil
	}
	if err != nil {
		return nil, err
	}
	if json.Unmarshal(raw, &book) != nil || book == nil {
		return nil, errors.New("invalid profiles")
	}
	for id, h := range book {
		if id == 0 || len(h) == 0 || h[len(h)-1].Version != len(h) {
			return nil, errors.New("invalid profile history")
		}
	}
	return book, nil
}

// Include only renewal figures on the landing page. Load notes and revisions on demand.
func (p *profileStore) summary() json.RawMessage {
	p.mu.Lock()
	defer p.mu.Unlock()
	if p.cached != nil {
		return p.cached
	}
	book, err := p.load()
	if err != nil {
		return nil
	}
	rows := map[uint32]map[string]string{}
	for id, h := range book {
		m := h[len(h)-1].Fields
		row := map[string]string{}
		for _, k := range []string{"到期日期", "续费金额", "计费周期", "币种"} {
			if m[k] != "" {
				row[k] = m[k]
			}
		}
		if len(row) > 0 {
			rows[id] = row
		}
	}
	p.cached, _ = json.Marshal(rows)
	return p.cached
}

func (f *serviceFleet) profile(g *gateway, body []byte, login string) []byte {
	denied := []byte(`{"error":"denied"}`)
	conflict := []byte(`{"error":"stale"}`)
	var msg struct {
		Profile profileRequest `json:"profile"`
	}
	dec := json.NewDecoder(bytes.NewReader(body))
	dec.DisallowUnknownFields()
	if !f.ready() || dec.Decode(&msg) != nil {
		return denied
	}
	q := msg.Profile
	p := &f.profiles
	if q.ID == 0 || len(q.At) == 0 || p.workspace == "" {
		return denied
	}
	p.mu.Lock()
	defer p.mu.Unlock()
	// Reference validation goes through the same Rust reader as the resource detail.
	ref, _ := json.Marshal(map[string]any{"read": map[string]any{"op": "details", "object": map[string]any{"id": q.ID, "at": q.At}, "wiki": false}})
	var result struct {
		Answer struct {
			At    struct{ Workspace string }
			Nodes []struct {
				ID    uint32
				Class struct{ Entity string }
			}
		}
	}
	if json.Unmarshal(f.exchangeOwner(ref), &result) != nil || result.Answer.At.Workspace != p.workspace || len(result.Answer.Nodes) != 1 {
		return conflict
	}
	node := result.Answer.Nodes[0]
	if node.ID != q.ID || (node.Class.Entity != "device" && node.Class.Entity != "project" && node.Class.Entity != "service" && node.Class.Entity != "domain") {
		return denied
	}
	book, err := p.load()
	if err != nil {
		return nil
	}
	h := book[q.ID]
	if q.Fields != nil {
		if !validFields(q.Fields) || (q.Source != "手动登记" && q.Source != "管理员整理" && q.Source != "账单核对" && q.Source != "外部助手") {
			return []byte(`{"error":"invalid"}`)
		}
		if len(h) != q.Version {
			return conflict
		}
		if len(h) == 0 && len(q.Fields) == 0 {
			return denied
		}
		if len(h) == 0 || !maps.Equal(h[len(h)-1].Fields, q.Fields) || h[len(h)-1].Source != q.Source {
			h = append(h, profileVersion{q.Fields, q.Source, time.Now().Unix(), len(h) + 1})
			book[q.ID] = h
			p.cached = nil
			raw, err := json.Marshal(book)
			if err != nil || len(raw) > 8<<20 || !g.sessions.valid(login, time.Now()) || !f.ready() || writePrivate(p.path, raw) != nil {
				return nil
			}
		}
	}
	raw, _ := json.Marshal(map[string]any{"history": h})
	return raw
}
