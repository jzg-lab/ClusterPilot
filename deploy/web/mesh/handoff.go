package mesh

import (
	"encoding/hex"
	"slices"
)

// Handoff is one executor's latest signed observation. Confirmation needs
// both endpoints, a matching manifest and the same operator-approved catalog.
type Handoff struct {
	From       string `json:"from"`
	To         string `json:"to"`
	Stage      string `json:"stage"`
	Generation uint64 `json:"generation"`
	Change     string `json:"change"`
	Scope      string `json:"scope"`
	Manifest   string `json:"manifest"`
}

func (h Handoff) valid(t Topology, v Inventory) bool {
	raw, err := hex.DecodeString(h.Change)
	if !t.Member(h.From) || !t.Member(h.To) || h.From == h.To || h.Generation < 1 || h.Generation > MaxRevision ||
		err != nil || len(raw) != 16 || hex.EncodeToString(raw) != h.Change || !checksum(h.Scope) || !checksum(h.Manifest) {
		return false
	}
	if h.Stage != "active" && (v.FreeSlots != 0 || !v.Draining) {
		return false
	}
	switch h.Stage {
	case "draining":
		return h.From == v.Node
	case "retired":
		return h.From == v.Node && len(v.Accepted)+len(v.Unsettled) == 0
	case "reserved":
		return h.To == v.Node && len(v.Accepted)+len(v.Unsettled) == 0
	case "active":
		return h.To == v.Node && !v.Draining
	default:
		return false
	}
}

func (c Catalog) handedOff(item Resource, source Inventory, records map[string]Inventory) (string, bool) {
	h := source.Handoff
	if h == nil || h.Stage != "retired" || h.From != item.Owner || item.ID != "preview-build" || item.Kind != "service" ||
		!slices.Contains(item.Allowed, h.To) || c.Domains[h.To] == c.Domains[h.From] {
		return "", false
	}
	dest := records[h.To]
	if dest.Handoff == nil || dest.Draining || dest.Verified[item.ID] != item.Revision || dest.Catalog != source.Catalog {
		return "", false
	}
	expected := *h
	expected.Stage = "active"
	return h.To, *dest.Handoff == expected
}
