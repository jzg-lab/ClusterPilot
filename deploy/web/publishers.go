package main

import (
	"bytes"
	"clusterpilot/web/internal/admission"
	"clusterpilot/web/mesh"
	"encoding/json"
	"os"
	"slices"
	"strings"
	"time"
)

const (
	publishersPath      = "/api/network/publishers"
	enrollPublisherPath = "/api/network/publishers/enroll"
	decidePublisherPath = "/api/network/publishers/decision"
)

type publisherStatus struct {
	admission.Device
	State      string `json:"state"`
	Observed   int64  `json:"observedAtMs,omitempty"`
	Generation uint64 `json:"generation,omitempty"`
	Expires    int64  `json:"expiresAtMs,omitempty"`
}
type publisherList struct {
	Revision uint64            `json:"revision"`
	Devices  []publisherStatus `json:"devices"`
}
type publisherControl struct {
	file     string
	feed     string
	registry admission.Registry
	reports  map[string]mesh.PublicationReport
}

func publisherPath(path string) bool {
	return path == publishersPath || path == enrollPublisherPath || path == decidePublisherPath
}

func loadPublishers(file, feed string) *publisherControl {
	p := admission.LoadRegistry(file)
	if p == nil {
		return nil
	}
	return &publisherControl{file, feed, *p, make(map[string]mesh.PublicationReport)}
}

// Registration stores public material only. Provisioning the underlying
// network authority still requires an independent, authenticated handoff.
func (p *publisherControl) change(x netInput, path, actor string, now time.Time) int {
	next := p.registry
	if next.Revision != x.revision || next.Revision >= mesh.MaxRevision {
		return 409
	}
	if len(next.Changes) > 0 && next.Changes[len(next.Changes)-1].At > now.UnixMilli() {
		return 409
	}
	next.Entries = slices.Clone(next.Entries)
	var row *admission.Entry
	if path == enrollPublisherPath {
		report, delivery, id := mesh.PublisherKeys(x.code)
		if id == "" || !admission.ValidLabel(x.name) || (x.host != "Mac" && x.host != "personal") {
			return 400
		}
		if len(next.Entries) >= 16 {
			return 409
		}
		for _, e := range next.Entries {
			r, d, _ := mesh.PublisherKeys(e.Code)
			if bytes.Equal(report, r) || bytes.Equal(report, d) || bytes.Equal(delivery, r) || bytes.Equal(delivery, d) || id == e.ID ||
				(e.Mode != "retired" && (strings.EqualFold(e.Name, x.name) || x.host == "Mac" && e.Host == "Mac")) {
				return 409
			}
		}
		next.Entries = append(next.Entries, admission.Entry{Device: admission.Device{ID: id, Name: x.name, Host: x.host, Mode: "registered"}, Code: x.code})
		row = &next.Entries[len(next.Entries)-1]
	} else {
		for i := range next.Entries {
			if next.Entries[i].ID == x.id {
				row = &next.Entries[i]
			}
		}
		if row == nil || row.Mode == "retired" {
			return 409
		}
		switch x.action {
		case "enable":
			if row.Mode != "registered" && row.Mode != "paused" {
				return 409
			}
			row.Mode = "enabled"
		case "pause":
			if row.Mode != "enabled" {
				return 409
			}
			row.Mode = "paused"
		case "retire":
			row.Mode = "retired"
		default:
			return 400
		}
	}
	next.Revision++
	row.Revision = next.Revision
	row.Changed = now.UnixMilli()
	next.Changes = append(slices.Clone(next.Changes), admission.Decision{ID: row.ID, At: row.Changed, Revision: row.Revision, Mode: row.Mode, Actor: actor})
	if len(next.Changes) > 64 {
		next.Changes = next.Changes[len(next.Changes)-64:]
	}
	raw, err := json.Marshal(next)
	if err != nil || writePrivate(p.file, raw) != nil {
		return 503
	}
	p.registry = next
	return 200
}

func (p *publisherControl) publication(a *admissionView) []byte {
	if a == nil || a.State == "unknown" || a.State == "expired" || a.State == "blocked" || a.Expires <= a.Observed || a.Expires-a.Observed > 604800000 {
		return nil
	}
	info, err := os.Lstat(p.feed)
	if err != nil || !info.Mode().IsRegular() || info.Mode().Perm()&0027 != 0 || info.Size() > admission.MaxBytes {
		return nil
	}
	raw, err := os.ReadFile(p.feed)
	decision, ok := admission.Parse(raw)
	if err != nil || !ok || decision.Policy.Version != a.Generation || decision.Policy.Expires != a.Expires/1000 || decision.Policy.Issued > a.Observed/1000 {
		return nil
	}
	return raw
}

func (n *network) publisherExchange(packet mesh.PublisherPacket, now time.Time) (mesh.PublisherReply, bool) {
	n.mu.Lock()
	defer n.mu.Unlock()
	var reply mesh.PublisherReply
	p := n.publisher
	if p == nil {
		return reply, false
	}
	r := packet.Report
	for _, entry := range p.registry.Entries {
		if entry.ID != r.ID {
			continue
		}
		key, _, _ := mesh.PublisherKeys(entry.Code)
		if !packet.Valid(n.boot, key, now) || r.At <= p.reports[r.ID].At || r.Revision > entry.Revision {
			return reply, false
		}
		p.reports[r.ID] = r
		reply.ID = entry.ID
		reply.Revision = entry.Revision
		reply.Action = entry.Mode
		if entry.Mode == "enabled" {
			admission := readAdmission(n.admissionFile, now)
			if admission != nil && (admission.State == "blocked" || admission.State == "expired" || admission.Expires > 0 && admission.Expires <= now.UnixMilli()) {
				reply.Action = "blocked"
			} else if raw := p.publication(admission); len(raw) > 0 {
				reply.Publication = raw
			} else {
				reply.Action = "unavailable"
			}
		}
		return reply, true
	}
	return reply, false
}

func (p *publisherControl) view(now time.Time, a *admissionView) *publisherList {
	if p == nil {
		return nil
	}
	out := &publisherList{Revision: p.registry.Revision, Devices: []publisherStatus{}}
	raw := p.publication(a)
	for _, entry := range p.registry.Entries {
		r := p.reports[entry.ID]
		item := publisherStatus{Device: entry.Device, State: "pending", Observed: r.At, Generation: r.Generation}
		switch {
		case r.At == 0:
		case r.At <= now.Add(-mesh.PublisherFresh).UnixMilli() || r.At > now.Add(5*time.Second).UnixMilli():
			item.State = "stale"
		case r.Revision != entry.Revision:
		case r.State == "stopped" && entry.Mode != "enabled":
			item.State = "stopped"
		case entry.Mode != "enabled":
		case a != nil && (a.State == "blocked" || a.State == "expired"):
			item.State = "blocked"
		case r.State == "running" && len(raw) > 0 && now.UnixMilli() < a.Expires && r.Generation == a.Generation && r.Digest == mesh.PublicationHash(raw):
			item.State = "running"
			item.Expires = a.Expires
		case r.State == "running":
			item.State = "unconfirmed"
		case r.State == "disconnected" || r.State == "fault":
			item.State = r.State
		}
		out.Devices = append(out.Devices, item)
	}
	return out
}
