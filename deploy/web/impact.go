package main

import (
	"clusterpilot/web/mesh"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"maps"
	"os"
	"path/filepath"
	"time"
)

type taskImpact struct {
	Node  string `json:"node"`
	Task  string `json:"task"`
	State string `json:"state"`
}

// A recent shared exit can invalidate a previously independent placement.
// Merge observed and configured groups only for the current calculation. The
// signed catalog hash must continue to refer to the unmodified inventory.
func effectiveCatalog(cat mesh.Catalog, shared []sharedEgress) mesh.Catalog {
	cat.Domains = maps.Clone(cat.Domains)
	for _, pair := range shared {
		left, right := cat.Domains[pair.First], cat.Domains[pair.Second]
		if left == "" || right == "" || left == right {
			continue
		}
		for node, domain := range cat.Domains {
			if domain == right {
				cat.Domains[node] = left
			}
		}
	}
	return cat
}

// Only operator-installed compact snapshots are consumed. The browser cannot
// upload them, name a file, issue a grant, or turn a preview into a reservation.
func evidenceFile(dir, name string, dst any) bool {
	if dir == "" {
		return false
	}
	parent, err := os.Lstat(dir)
	if err != nil || !parent.IsDir() || parent.Mode().Perm()&0022 != 0 {
		return false
	}
	path := filepath.Join(dir, name)
	fi, err := os.Lstat(path)
	if err != nil || !fi.Mode().IsRegular() || fi.Mode().Perm()&0022 != 0 || fi.Size() > 8192 {
		return false
	}
	raw, err := os.ReadFile(path)
	return err == nil && mesh.Decode(raw, dst) == nil
}

func (n *network) assess(s snapshot, id string, now time.Time) removal {
	v := preview(s, id)
	v.Resources = []mesh.Outcome{}
	v.Tasks = []taskImpact{}
	v.Executors = []executorView{}
	v.ValidUntil = now.Add(30 * time.Second).UnixMilli()
	// Expiry can only shorten the review window. Include both the bindings
	// and accepted evidence in the version, never wall time of the request.
	digest := sha256.New()
	add := func(x any) { b, _ := json.Marshal(x); digest.Write(b); digest.Write([]byte{0}) }
	add(id)
	add(s.Policy)
	add(s.Paths)
	add(s.Nodes)
	add(s.SharedEgress)
	add(s.StandbyAdmission)
	add(s.PublisherDevices)
	if s.PublisherDevices != nil {
		for _, d := range s.PublisherDevices.Devices {
			if d.Observed > 0 && d.State != "stale" {
				v.ValidUntil = min(v.ValidUntil, d.Observed+mesh.PublisherFresh.Milliseconds())
			}
			if d.Expires > now.UnixMilli() {
				v.ValidUntil = min(v.ValidUntil, d.Expires)
			}
		}
	}
	if info := v.ReadDelivery; info != nil {
		add(info)
		if info.Observed > 0 {
			v.ValidUntil = min(v.ValidUntil, info.Observed+deliveryLifetime.Milliseconds())
		}
		if info.State == "confirmed" {
			v.ValidUntil = min(v.ValidUntil, info.ValidUntil)
		}
	}
	if m := s.StandbyAdmission; m != nil && m.State == "running" {
		v.ValidUntil = min(v.ValidUntil, m.Observed+40000, m.Expires)
	}
	for _, x := range s.Nodes {
		if x.Observed > 0 && x.State != "stale" {
			v.ValidUntil = min(v.ValidUntil, x.Observed+mesh.Fresh.Milliseconds())
		}
	}
	var cat mesh.Catalog
	if n.topology.Member(id) && evidenceFile(n.exitDir, "catalog.json", &cat) && cat.ValidFor(n.topology) {
		add(cat)
		v.Generation = cat.Generation
		binding := cat.Fingerprint()
		records := map[string]mesh.Inventory{}
		for _, x := range s.Nodes {
			var w mesh.Witness
			if !evidenceFile(n.exitDir, x.Node+".json", &w) || !w.VerifyFor(n.topology, x.Node, binding, n.keys[x.Node], now) ||
				x.State != "applied" {
				v.Unknown = append(v.Unknown, finding{"inventory_confirmation", x.Node})
				continue
			}
			inv := w.Inventory
			records[x.Node] = inv
			e := executorView{Node: x.Node, At: inv.Observed, Draining: inv.Draining, Free: inv.FreeSlots, Accepted: len(inv.Accepted), Unsettled: len(inv.Unsettled)}
			if inv.Handoff != nil {
				e.Stage = inv.Handoff.Stage
				e.Change = inv.Handoff.Change
			}
			v.Executors = append(v.Executors, e)
			add(inv)
			v.ValidUntil = min(v.ValidUntil, inv.Observed+mesh.Fresh.Milliseconds())
			if id == x.Node || inv.Draining {
				for _, task := range inv.Accepted {
					v.Tasks = append(v.Tasks, taskImpact{x.Node, task, "accepted"})
				}
				for _, task := range inv.Unsettled {
					v.Tasks = append(v.Tasks, taskImpact{x.Node, task, "unsettled"})
				}
				if len(inv.Accepted) > 0 {
					v.Blockers = append(v.Blockers, finding{"in_flight", x.Node})
				}
				if len(inv.Unsettled) > 0 {
					v.Blockers = append(v.Blockers, finding{"unsettled_result", x.Node})
				}
			}
		}
		v.Resources = effectiveCatalog(cat, s.SharedEgress).Simulate(id, records)
		for _, item := range v.Resources {
			switch item.Reason {
			case "named_endpoint_lost", "copy_verified", "replacement_candidate", "handoff_confirmed":
			case "provider_unconfirmed", "owner_unconfirmed":
				v.Unknown = append(v.Unknown, finding{item.Reason, item.Owner})
			default:
				v.Blockers = append(v.Blockers, finding{item.Reason, item.Owner})
			}
		}
	} else if n.topology.Member(id) {
		v.Unknown = append(v.Unknown, finding{"resource_catalog", id})
	}
	v.Next = v.nextAction()
	v.Evidence = hex.EncodeToString(digest.Sum(nil))
	return v
}
