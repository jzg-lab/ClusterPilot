package main

import (
	"bytes"
	"crypto/ed25519"
	"encoding/base64"
	"encoding/json"
	"io"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"clusterpilot/web/mesh"
)

func TestRosterOperatorAndOfflineDevice(t *testing.T) {
	base := mesh.Roster{Network: "regression", Deployment: mesh.Deployment{
		Generation: 1, Controller: "controller", Contacts: [2]string{"front", "back"},
		AdmissionSource: "front", PublisherRelay: "back", Hosts: map[string]mesh.Host{
			"controller": {Kind: "member", Incarnation: 1}, "front": {Kind: "member", Incarnation: 1},
			"back": {Kind: "relay", Incarnation: 1},
		}}, ReportKeys: map[string]ed25519.PublicKey{}}
	for _, id := range []string{"controller", "front"} {
		base.ReportKeys[id], _, _ = ed25519.GenerateKey(nil)
	}
	operator, device := t.TempDir(), t.TempDir()
	t.Chdir(operator)
	input, _ := json.Marshal(base)
	var initial, proposal bytes.Buffer
	if proposeRoster([]string{"roster-bootstrap"}, bytes.NewReader(input), &initial) != nil {
		t.Fatal("operator bootstrap")
	}
	if proposeRoster([]string{"roster-bootstrap"}, bytes.NewReader(input), io.Discard) == nil {
		t.Fatal("overwrote original authority")
	}
	pub, priv, _ := ed25519.GenerateKey(nil)
	key := base64.StdEncoding.EncodeToString(pub)
	if proposeRoster([]string{"roster-propose", "remote", "newplace", key}, bytes.NewReader(initial.Bytes()), &proposal) != nil {
		t.Fatal("proposal")
	}
	for _, bad := range [][]string{
		{"roster-propose", "remote", "newplace", key},
		{"roster-propose", "other", "newplace", key},
		{"roster-propose", "back", "newplace", key},
		{"roster-propose", "other", "newplace", "invalid"},
	} {
		if proposeRoster(bad, bytes.NewReader(proposal.Bytes()), io.Discard) == nil {
			t.Fatal("invalid proposal", bad[1])
		}
	}
	pinData, err := os.ReadFile(filepath.Join(operator, "roster-pin.json"))
	var pin mesh.RosterPin
	var current mesh.SignedRoster
	if err != nil || mesh.Decode(pinData, &pin) != nil || mesh.DecodeRoster(proposal.Bytes(), &current) != nil || !current.Valid(pin) {
		t.Fatal("proposal validation")
	}
	t.Chdir(device)
	if exclusive("roster-pin.json", pinData) != nil || exclusive("report.seed", priv.Seed()) != nil {
		t.Fatal("device provisioning")
	}
	var out bytes.Buffer
	if localRoster([]string{"roster-prepare", "remote", "1"}, nil, &out) != nil ||
		localRoster([]string{"roster-local"}, nil, &out) == nil {
		t.Fatal("unconfirmed state")
	}
	boot := strings.Repeat("b", 24)
	pulls, acks := 0, 0
	exchange := func(path string, src, dst any) bool {
		if path == mesh.RosterChallenge {
			*dst.(*string) = boot
			return true
		}
		packet := src.(mesh.RosterPacket)
		if path != mesh.RosterEndpoint || !current.Roster.Accepts(packet, boot, time.Now()) {
			t.Fatal("device report")
		}
		if packet.Report.Stored == current.Roster.Mark() {
			acks++
			raw, err := os.ReadFile("roster-local.json")
			var disk mesh.RosterCopy
			if err != nil || mesh.DecodeRoster(raw, &disk) != nil || disk.Current == nil ||
				disk.Current.Roster.Mark() != packet.Report.Stored || !disk.Matches(pin, pub) {
				t.Fatal("acknowledged before saving")
			}
		} else {
			pulls++
		}
		*dst.(*mesh.SignedRoster) = current
		return true
	}
	if localRoster([]string{"roster-sync"}, exchange, &out) != nil || localRoster([]string{"roster-sync"}, exchange, &out) != nil ||
		pulls != 1 || acks != 2 {
		t.Fatal("repeat delivery", pulls, acks)
	}
	if localRoster([]string{"roster-prepare", "remote", "1"}, nil, &out) == nil {
		t.Fatal("reset current generation")
	}
	offline := func(string, any, any) bool { return false }
	if localRoster([]string{"roster-sync"}, offline, &out) == nil || localRoster([]string{"roster-local"}, nil, &out) != nil ||
		!strings.Contains(out.String(), "generation=2") || strings.Contains(out.String(), key) {
		t.Fatal("offline recovery")
	}
	if _, err := os.Stat("order.json"); !os.IsNotExist(err) {
		t.Fatal("changed v1 policy")
	}
	if os.WriteFile("roster-local.json", []byte("{"), 0600) != nil ||
		localRoster([]string{"roster-sync"}, exchange, &out) == nil || localRoster([]string{"roster-local"}, nil, &out) == nil {
		t.Fatal("corruption")
	}
}
