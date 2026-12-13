package main

import (
	"encoding/json"
	"os"
	"time"
)

// Local supervisor liveness cannot prove a successful remote cold join.
// The public API never exposes member records, keys or the signed evidence.
type admissionView struct {
	State      string `json:"state"`
	Observed   int64  `json:"observedAtMs"`
	Expires    int64  `json:"expiresAtMs"`
	Generation uint64 `json:"generation"`
}

func readAdmission(file string, now time.Time) *admissionView {
	if file == "" {
		return nil
	}
	fi, err := os.Lstat(file)
	if os.IsNotExist(err) {
		return nil
	}
	unknown := &admissionView{State: "unknown"}
	if err != nil || !fi.Mode().IsRegular() || fi.Mode().Perm()&0022 != 0 || fi.Size() > 512 {
		return unknown
	}
	raw, err := os.ReadFile(file)
	var a admissionView
	if err != nil || json.Unmarshal(raw, &a) != nil || a.Observed <= now.Add(-40*time.Second).UnixMilli() ||
		a.Observed > now.Add(time.Second).UnixMilli() || a.Generation == 0 {
		return unknown
	}
	switch a.State {
	case "running":
		if a.Expires <= now.UnixMilli() || a.Expires > now.Add(7*24*time.Hour).UnixMilli() {
			return unknown
		}
	case "expired", "blocked", "pending", "unreachable":
	default:
		return unknown
	}
	return &a
}
