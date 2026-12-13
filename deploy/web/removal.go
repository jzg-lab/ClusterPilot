package main

import "clusterpilot/web/mesh"

type sharedEgress struct {
	First  string `json:"first"`
	Second string `json:"second"`
}

// The network preview has no execution token. Even a healthy alternate
// connector does not prove fresh admission, a service handoff or a backup.
type finding struct {
	Reason string `json:"reason"`
	Node   string `json:"node"`
}
type removal struct {
	ReviewID     string         `json:"reviewId,omitempty"`
	Rechecked    bool           `json:"rechecked"`
	Next         string         `json:"nextAction"`
	Executors    []executorView `json:"executors"`
	Node         string         `json:"node"`
	Revision     uint64         `json:"revision"`
	AsOf         int64          `json:"asOfMs"`
	CanRemove    bool           `json:"canRemove"`
	Alternative  string         `json:"alternative,omitempty"`
	Affected     []route        `json:"affected"`
	Blockers     []finding      `json:"blockers"`
	Unknown      []finding      `json:"unknown"`
	Resources    []mesh.Outcome `json:"resources"`
	Tasks        []taskImpact   `json:"tasks"`
	Evidence     string         `json:"evidenceId"`
	ValidUntil   int64          `json:"validUntilMs"`
	Generation   uint64         `json:"catalogGeneration,omitempty"`
	ReadDelivery *deliveryView  `json:"readDelivery,omitempty"`
}

func preview(s snapshot, id string) removal {
	v := removal{Node: id, Revision: s.Policy.Revision, AsOf: s.At, Affected: []route{}, Blockers: []finding{}, Unknown: []finding{}}
	t := s.topology
	if v.Alternative = t.Alternate(id); v.Alternative != "" {
		v.Blockers = append(v.Blockers, finding{"replace_contact", id})
		v.Unknown = append(v.Unknown, finding{"cold_start_after_exit", v.Alternative})
		if !t.IsPilot() {
			switch {
			case t.Domain(id) == "" || t.Domain(v.Alternative) == "":
				v.Unknown = append(v.Unknown, finding{"contact_domain_unconfirmed", v.Alternative})
			case t.Domain(id) == t.Domain(v.Alternative):
				v.Blockers = append(v.Blockers, finding{"shared_contact_domain", v.Alternative})
			}
		}
	}
	if len(s.Publishers) == 1 && s.Publishers[0] == id {
		v.Blockers = append(v.Blockers, finding{"sole_admission_publisher", id})
	}
	independent := false
	if s.PublisherDevices != nil {
		for _, d := range s.PublisherDevices.Devices {
			if d.State == "running" && d.Host != id && d.Host != t.Controller() && id != t.PublisherRelay() {
				independent = true
			}
			if d.Host == id && (d.Mode == "enabled" || (d.Mode == "retired" || d.Mode == "paused") && d.State != "stopped") {
				v.Blockers = append(v.Blockers, finding{"publisher_on_member", d.ID})
			}
			if id == t.PublisherRelay() && d.Mode == "enabled" {
				v.Unknown = append(v.Unknown, finding{"publisher_relay_dependency", d.ID})
			}
		}
	}
	if id == t.AdmissionSource() && len(s.Publishers) > 1 && !independent {
		v.Unknown = append(v.Unknown, finding{"admission_without_management_host", t.Controller()})
		v.Blockers = append(v.Blockers, finding{"no_independent_publisher", id})
	}
	if t.IsPilot() && (id == pilotReadSource || id == pilotReadTarget) {
		v.ReadDelivery = s.ReadDelivery
		switch {
		case s.ReadDelivery == nil || s.ReadDelivery.State == "unknown":
			v.Unknown = append(v.Unknown, finding{"read_delivery_unknown", id})
		case s.ReadDelivery.State == "confirmed":
			v.Blockers = append(v.Blockers, finding{"active_peer_grant", id})
		case s.ReadDelivery.State != "withdrawn":
			v.Unknown = append(v.Unknown, finding{"read_withdrawal_unconfirmed", id})
		}
	}
	for _, x := range s.Nodes {
		if x.State == "unknown" || x.State == "stale" || x.State == "unregistered" || x.State == "conflict" || x.State == "pending" {
			v.Unknown = append(v.Unknown, finding{"member_confirmation", x.Node})
			continue
		}
		if x.Node == id {
			continue
		}
		if v.Alternative != "" && v.Alternative != x.Node {
			switch x.Links[v.Alternative] {
			case "up":
			case "down", "missing":
				v.Blockers = append(v.Blockers, finding{"no_alternate_link", x.Node})
			default:
				v.Unknown = append(v.Unknown, finding{"alternate_link", x.Node})
			}
		}
	}
	for _, r := range s.Paths {
		if r.From == id || r.To == id || r.Via == id || r.Via == "unknown" {
			v.Affected = append(v.Affected, r)
		}
	}
	for _, pair := range s.SharedEgress {
		if pair.First == id {
			v.Unknown = append(v.Unknown, finding{"shared_egress", pair.Second})
		}
		if pair.Second == id {
			v.Unknown = append(v.Unknown, finding{"shared_egress", pair.First})
		}
	}
	if t.Member(id) {
		if !t.IsPilot() {
			// The legacy two-party delivery record cannot cover another roster.
			v.Unknown = append(v.Unknown, finding{"read_delivery_unknown", id})
		}
		v.Unknown = append(v.Unknown, finding{"accepted_work", id}, finding{"verified_copies", id}, finding{"replacement_capacity", id})
	}
	v.Unknown = append(v.Unknown, finding{"withdrawal_receipts", id})
	return v
}
