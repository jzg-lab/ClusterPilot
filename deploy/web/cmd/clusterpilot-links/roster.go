package main

import (
	"crypto/ed25519"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"strconv"
	"syscall"

	"clusterpilot/web/mesh"
)

// The offline operator uses a separate directory and authority. No daemon,
// web endpoint or device command reads roster-authority.seed.
func proposeRoster(args []string, in io.Reader, out io.Writer) error {
	raw, err := io.ReadAll(io.LimitReader(in, mesh.RosterLimit+1))
	if err != nil {
		return unavailable
	}
	if len(args) == 1 && args[0] == "roster-bootstrap" {
		var base mesh.Roster
		if mesh.DecodeRoster(raw, &base) != nil || base.Deployment.Generation != 1 {
			return unavailable
		}
		pub, priv, err := ed25519.GenerateKey(nil)
		if err != nil {
			return unavailable
		}
		pin := mesh.RosterPin{Network: base.Network, Controller: base.Deployment.Controller, Authority: pub}
		signed := base.Sign(priv)
		pinData, _ := json.Marshal(pin)
		state, _ := json.Marshal(struct {
			Active mesh.SignedRoster `json:"active"`
		}{signed})
		if !signed.Valid(pin) || exclusive("roster-authority.seed", priv.Seed()) != nil ||
			exclusive("roster-pin.json", pinData) != nil || exclusive("roster-state.json", state) != nil {
			return unavailable
		}
		return json.NewEncoder(out).Encode(signed)
	}
	if len(args) != 4 || args[0] != "roster-propose" {
		return unavailable
	}
	var previous mesh.SignedRoster
	var pin mesh.RosterPin
	trust, err := readPrivate("roster-pin.json")
	if err != nil || mesh.Decode(trust, &pin) != nil || mesh.DecodeRoster(raw, &previous) != nil || !previous.Valid(pin) {
		return unavailable
	}
	pub, err := base64.StdEncoding.DecodeString(args[3])
	if err != nil || base64.StdEncoding.EncodeToString(pub) != args[3] {
		return unavailable
	}
	next, ok := previous.Roster.Add(args[1], args[2], pub)
	if !ok || !next.MayExtend(previous.Roster) {
		return unavailable
	}
	seed, err := readPrivate("roster-authority.seed")
	if err != nil || len(seed) != ed25519.SeedSize {
		return unavailable
	}
	proposal := next.Sign(ed25519.NewKeyFromSeed(seed))
	if !proposal.Valid(pin) {
		return unavailable
	}
	return json.NewEncoder(out).Encode(proposal)
}

func localRoster(args []string, exchange send, out io.Writer) error {
	// A directory lock survives atomic replacement of the state file.
	dir, err := os.Open(".")
	if err != nil {
		return unavailable
	}
	defer dir.Close()
	if syscall.Flock(int(dir.Fd()), syscall.LOCK_EX|syscall.LOCK_NB) != nil {
		return unavailable
	}
	const file = "roster-local.json"
	var pin mesh.RosterPin
	trust, err := readPrivate("roster-pin.json")
	if err != nil || mesh.Decode(trust, &pin) != nil || !pin.Valid() {
		return unavailable
	}
	seed, err := readPrivate("report.seed")
	if err != nil || len(seed) != ed25519.SeedSize {
		return unavailable
	}
	key := ed25519.NewKeyFromSeed(seed)
	var state mesh.RosterCopy
	if len(args) == 3 && args[0] == "roster-prepare" {
		state.Node = args[1]
		state.Incarnation, err = strconv.ParseUint(args[2], 10, 64)
		if err != nil || !state.Matches(pin, key.Public().(ed25519.PublicKey)) {
			return unavailable
		}
		data, _ := json.Marshal(state)
		return exclusive(file, data)
	}
	inspect := len(args) == 3 && (args[0] == "roster-inspect" || args[0] == "roster-compare") && filepath.IsAbs(args[1])
	if !inspect && (len(args) != 1 || args[0] != "roster-local" && args[0] != "roster-sync") {
		return unavailable
	}
	raw, err := readBoundedPrivate(file, mesh.RosterLimit)
	if err != nil || mesh.DecodeRoster(raw, &state) != nil || !state.Matches(pin, key.Public().(ed25519.PublicKey)) {
		return unavailable
	}
	if args[0] == "roster-sync" {
		if err = state.Sync(pin, key, exchange, func(next mesh.RosterCopy) error {
			data, err := json.Marshal(next)
			if err != nil || len(data) > mesh.RosterLimit {
				return unavailable
			}
			return saveLocal(file, data)
		}); err != nil {
			return unavailable
		}
	}
	if state.Current == nil {
		return unavailable
	}
	if inspect {
		return inspectRoster(state, key, args[1], args[2], args[0] == "roster-compare", os.Stdin, out, nil)
	}
	mark := state.Current.Roster.Mark()
	_, err = fmt.Fprintf(out, "comparison node=%s generation=%d digest=%s members=%d\n", state.Node, mark.Generation, mark.Digest, len(state.Current.Roster.ReportKeys))
	return err
}
