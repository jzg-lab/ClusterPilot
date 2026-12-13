package main

import (
	"net/http"
	"net/url"
	"slices"
	"strconv"
	"time"
)

type capacity struct {
	OS              string `json:"os"`
	Arch            string `json:"arch"`
	CPUThreads      uint32 `json:"cpu_threads"`
	MemoryTotal     uint64 `json:"memory_total_bytes"`
	MemoryAvailable uint64 `json:"memory_available_bytes"`
	DiskTotal       uint64 `json:"disk_total_bytes"`
	DiskAvailable   uint64 `json:"disk_available_bytes"`
}
type capacitySample struct {
	Node      string    `json:"node"`
	RequestID string    `json:"request_id"`
	SampledAt time.Time `json:"sampled_at"`
	Resources *capacity `json:"resources"`
}

const sampleLifetime = 2 * time.Minute

func (s capacitySample) valid(now time.Time) bool {
	c := s.Resources
	age := now.Sub(s.SampledAt)
	return c != nil && age >= -10*time.Second && age < sampleLifetime &&
		validID(c.OS) && validID(c.Arch) && c.CPUThreads > 0 && c.MemoryTotal > 0 && c.MemoryAvailable <= c.MemoryTotal &&
		c.DiskTotal > 0 && c.DiskAvailable <= c.DiskTotal
}

type requirements struct {
	threads uint64
	memory  uint64
	disk    uint64
	arch    string
	os      string
}

func parseRequirements(q url.Values) (requirements, bool) {
	var spec requirements
	for key, values := range q {
		if len(values) != 1 {
			return spec, false
		}
		v := values[0]
		switch key {
		case "arch", "os":
			if !validID(v) {
				return spec, false
			}
			if key == "os" {
				spec.os = v
			} else {
				spec.arch = v
			}
		case "cpu_threads", "memory_mib", "disk_mib":
			number, err := strconv.ParseUint(v, 10, 32)
			if err != nil {
				return spec, false
			}
			switch key {
			case "cpu_threads":
				spec.threads = number
			case "memory_mib":
				spec.memory = number << 20
			case "disk_mib":
				spec.disk = number << 20
			}
		default:
			return spec, false
		}
	}
	return spec, true
}

type candidate struct {
	Node      string     `json:"node"`
	RequestID string     `json:"request_id,omitempty"`
	Reason    string     `json:"reason"`
	Resources *capacity  `json:"resources,omitempty"`
	SampledAt *time.Time `json:"sampled_at,omitempty"`
}

func (spec requirements) assess(node string, e event, now time.Time) candidate {
	result := candidate{Node: node, Reason: "not_sampled", RequestID: e.RequestID}
	if e.Result == "" {
		return result
	}
	if e.Result != "ok" {
		result.Reason = e.Result
		return result
	}
	if e.SampledAt == nil || !(capacitySample{SampledAt: *e.SampledAt, Resources: e.Resources}).valid(now) ||
		now.Sub(e.At) >= sampleLifetime || now.Before(e.At) {
		result.Reason = "stale"
		return result
	}
	c := e.Resources
	result.Resources = c
	result.SampledAt = e.SampledAt
	switch {
	case spec.os != "" && c.OS != spec.os:
		result.Reason = "os"
	case spec.arch != "" && c.Arch != spec.arch:
		result.Reason = "arch"
	case spec.disk > c.DiskAvailable:
		result.Reason = "disk"
	case spec.memory > c.MemoryAvailable:
		result.Reason = "memory"
	case spec.threads > uint64(c.CPUThreads):
		result.Reason = "cpu"
	default:
		result.Reason = "fits"
	}
	return result
}

// Only samples recorded for this principal are eligible. No implicit network
// fan-out. A match does not grant execution rights or reserve any resources.
func (c controller) candidates(w http.ResponseWriter, r *http.Request) {
	name, _ := c.identify(r)
	if name == "" {
		respond(w, 401, failure{Error: "unauthenticated"})
		return
	}
	params, err := url.ParseQuery(r.URL.RawQuery)
	spec, ok := parseRequirements(params)
	if err != nil || !ok {
		respond(w, 400, failure{Error: "invalid_requirements"})
		return
	}
	rows := []candidate{}
	for _, id := range c.agents[name].resourceNodes {
		if !c.nodes[id].joined(id) {
			continue
		}
		c.audit.mu.Lock()
		event := c.audit.latest[historyKey{source: c.source, node: id, agent: name, action: "resources"}]
		c.audit.mu.Unlock()
		rows = append(rows, spec.assess(id, event, time.Now()))
	}
	slices.SortStableFunc(rows, func(a, b candidate) int {
		if a.Reason == "fits" && b.Reason == "fits" {
			if a.Resources.MemoryAvailable > b.Resources.MemoryAvailable {
				return -1
			}
			if a.Resources.MemoryAvailable < b.Resources.MemoryAvailable {
				return 1
			}
		} else if a.Reason == "fits" {
			return -1
		} else if b.Reason == "fits" {
			return 1
		}
		return 0
	})
	respond(w, 200, struct {
		Source string      `json:"source"`
		Agent  string      `json:"agent"`
		Nodes  []candidate `json:"nodes"`
	}{c.source, name, rows})
}
