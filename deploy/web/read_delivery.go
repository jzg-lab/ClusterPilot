package main

import (
	"clusterpilot/web/mesh"
	"os"
	"time"
)

// Local receipt evidence only. An acknowledgement is neither proof of a
// working path nor permission to submit a read or remove a member.
const deliveryLifetime = 40 * time.Second

// This record only covers the explicitly approved v1 business direction.
// Moving a network role to another member cannot move that grant.
const pilotReadSource = "B"
const pilotReadTarget = "C"

type deliveryRecipient struct {
	Node      string `json:"node"`
	Confirmed bool   `json:"confirmed"`
}
type deliveryRecord struct {
	Observed        int64               `json:"observedAtMs"`
	Version         uint64              `json:"version"`
	Recipients      []deliveryRecipient `json:"recipients"`
	RouteListed     bool                `json:"routeListed"`
	DeviceUntil     int64               `json:"deviceUntilMs"`
	Withdraw        bool                `json:"withdraw"`
	WindowConfirmed bool                `json:"windowConfirmed"`
	WindowUntil     int64               `json:"windowUntilMs"`
}
type deliveryView struct {
	deliveryRecord
	State      string `json:"state"`
	ValidUntil int64  `json:"validUntilMs,omitempty"`
}

func delivery(path string, now time.Time) *deliveryView {
	if path == "" {
		return nil
	}
	unknown := &deliveryView{State: "unknown"}
	meta, err := os.Lstat(path)
	if err != nil || !meta.Mode().IsRegular() || meta.Size() > 1024 || meta.Mode().Perm()&0022 != 0 {
		return unknown
	}
	raw, err := os.ReadFile(path)
	var v deliveryRecord
	if err != nil || mesh.Decode(raw, &v) != nil || v.Observed <= now.Add(-deliveryLifetime).UnixMilli() ||
		v.Observed > now.Add(time.Second).UnixMilli() || v.Version == 0 || v.Version > mesh.MaxRevision ||
		len(v.Recipients) != 2 || v.Recipients[0].Node != pilotReadSource || v.Recipients[1].Node != pilotReadTarget ||
		v.DeviceUntil <= 0 || v.DeviceUntil > v.Observed+int64(7*24*time.Hour/time.Millisecond) ||
		v.WindowUntil < 0 || v.WindowUntil > v.Observed+int64(7*24*time.Hour/time.Millisecond) ||
		(v.WindowUntil > 0) != (v.WindowConfirmed && !v.Withdraw) {
		return unknown
	}
	out := &deliveryView{deliveryRecord: v, State: "pending"}
	if !v.Recipients[0].Confirmed || !v.Recipients[1].Confirmed || !v.WindowConfirmed {
		return out
	}
	switch {
	case !v.RouteListed && v.Withdraw:
		out.State = "withdrawn"
	case v.DeviceUntil <= now.UnixMilli() || (!v.Withdraw && v.WindowUntil <= now.UnixMilli()):
		out.State = "expired"
	case v.RouteListed && !v.Withdraw:
		out.State = "confirmed"
		out.ValidUntil = min(v.DeviceUntil, v.WindowUntil)
	}
	return out
}
