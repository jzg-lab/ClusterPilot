package admission

import (
	"bytes"
	"clusterpilot/web/mesh"
	"encoding/json"
	"os"
	"strings"
	"unicode"
	"unicode/utf8"
)

type Device struct {
	ID       string `json:"id"`
	Name     string `json:"name"`
	Host     string `json:"host"`
	Mode     string `json:"mode"`
	Revision uint64 `json:"revision"`
	Changed  int64  `json:"changedAtMs"`
}
type Entry struct {
	Device
	Code string `json:"code"`
}
type Decision struct {
	ID       string `json:"id"`
	At       int64  `json:"atMs"`
	Revision uint64 `json:"revision"`
	Mode     string `json:"mode"`
	Actor    string `json:"browserId"`
}
type Registry struct {
	Revision uint64     `json:"revision"`
	Entries  []Entry    `json:"entries"`
	Changes  []Decision `json:"changes"`
}

func transition(old, next string) bool {
	switch old {
	case "":
		return next == "registered"
	case "registered", "paused":
		return next == "enabled" || next == "retired"
	case "enabled":
		return next == "paused" || next == "retired"
	}
	return false
}
func ValidLabel(s string) bool {
	if s == "" || len(s) > 96 || !utf8.ValidString(s) || utf8.RuneCountInString(s) > 32 || strings.TrimSpace(s) != s {
		return false
	}
	for _, r := range s {
		if !unicode.IsLetter(r) && !unicode.IsDigit(r) && !strings.ContainsRune("-_ .", r) {
			return false
		}
	}
	return true
}
func validPublisherMode(s string) bool {
	return s == "registered" || s == "enabled" || s == "paused" || s == "retired"
}

func LoadRegistry(file string) *Registry {
	meta, err := os.Lstat(file)
	if err != nil || !meta.Mode().IsRegular() || meta.Mode().Perm() != 0600 || meta.Size() > 32768 {
		return nil
	}
	raw, err := os.ReadFile(file)
	var p Registry
	if err != nil || json.Unmarshal(raw, &p) != nil || p.Revision == 0 || p.Revision > mesh.MaxRevision ||
		p.Entries == nil || len(p.Entries) > 16 || p.Changes == nil || len(p.Changes) > 64 {
		return nil
	}
	canonical, _ := json.Marshal(p)
	if !bytes.Equal(bytes.TrimSpace(raw), canonical) {
		return nil
	}
	seen := map[string]bool{}
	names := map[string]bool{}
	hasMac := false
	for _, entry := range p.Entries {
		report, delivery, id := mesh.PublisherKeys(entry.Code)
		if id == "" || id != entry.ID || seen[id] || seen[string(report)] || seen[string(delivery)] || !ValidLabel(entry.Name) ||
			(entry.Host != "Mac" && entry.Host != "personal") || entry.Revision < 2 || entry.Revision > p.Revision ||
			entry.Changed <= 0 || !validPublisherMode(entry.Mode) {
			return nil
		}
		if entry.Mode != "retired" {
			name := strings.ToLower(entry.Name)
			if names[name] || entry.Host == "Mac" && hasMac {
				return nil
			}
			names[name] = true
			hasMac = hasMac || entry.Host == "Mac"
		}
		seen[id] = true
		seen[string(report)] = true
		seen[string(delivery)] = true
	}
	if len(p.Changes) != min(64, int(p.Revision-1)) {
		return nil
	}
	latest := map[string]Decision{}
	var previous int64
	for i, event := range p.Changes {
		if len(event.ID) != 22 || !seen[event.ID] || event.Revision != p.Revision-uint64(len(p.Changes)-1-i) || !validPublisherMode(event.Mode) ||
			len(event.Actor) != 22 || event.At <= 0 || event.At < previous {
			return nil
		}
		last := latest[event.ID]
		if (last.Revision != 0 || p.Changes[0].Revision == 2) && !transition(last.Mode, event.Mode) {
			return nil
		}
		latest[event.ID] = event
		previous = event.At
	}
	for _, e := range p.Entries {
		last, ok := latest[e.ID]
		if ok {
			if e.Mode != last.Mode || e.Changed != last.At || e.Revision != last.Revision {
				return nil
			}
		} else if len(p.Changes) == 0 || e.Revision >= p.Changes[0].Revision {
			return nil
		}
	}
	return &p
}
