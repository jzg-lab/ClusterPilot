// clusterpilot-links runs beside one existing EasyTier instance. It only adds
// missing, pre-provisioned contacts. It never loads the mesh identity or grants.
package main

import (
	"bytes"
	"crypto/ed25519"
	"crypto/rand"
	"crypto/tls"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"os"
	"path/filepath"
	"time"

	"clusterpilot/web/mesh"
)

const origin = "https://cluster.aglearn.ai"

var unavailable = errors.New("links unavailable, verify provisioning and local state")
var httpClient = &http.Client{
	Timeout:       6 * time.Second,
	CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse },
	Transport:     &http.Transport{TLSClientConfig: &tls.Config{MinVersion: tls.VersionTLS12}, IdleConnTimeout: 45 * time.Second, MaxResponseHeaderBytes: 16384, DisableCompression: true},
}

func post(path string, src, dst any) bool {
	raw, err := json.Marshal(src)
	if err != nil {
		return false
	}
	res, err := httpClient.Post(origin+path, "application/json", bytes.NewReader(raw))
	if err != nil {
		return false
	}
	defer res.Body.Close()
	limit, decode := int64(1024), mesh.Decode
	if path == mesh.RosterEndpoint {
		limit, decode = mesh.RosterLimit, mesh.DecodeRoster
	}
	data, err := io.ReadAll(io.LimitReader(res.Body, limit+1))
	return err == nil && res.StatusCode == 200 && int64(len(data)) <= limit && decode(data, dst) == nil
}

type send func(string, any, any) bool

func syncOrder(r mesh.Report, key ed25519.PrivateKey, exchange send, save func(mesh.Policy) error) (mesh.Policy, bool) {
	var next mesh.Policy
	if !exchange(mesh.Challenge, struct{}{}, &r.Boot) || len(r.Boot) != 24 {
		return r.Policy, false
	}
	if !exchange(mesh.Endpoint, r.Sign(key), &next) || !r.Policy.Accept(next) {
		return r.Policy, false
	}
	if next != r.Policy && save(next) != nil {
		return r.Policy, false
	}
	return next, true
}

func readPrivate(file string) ([]byte, error) {
	return readBoundedPrivate(file, 2048)
}
func readBoundedPrivate(file string, limit int64) ([]byte, error) {
	fi, err := os.Lstat(file)
	if err != nil || !fi.Mode().IsRegular() || fi.Size() > limit {
		return nil, unavailable
	}
	// systemd 257 may expose the read-only endpoint inventory via a
	// per-service ACL with a 0440 mode. The signing key and order must
	// always remain owner-only, including on that systemd version.
	aclInventory := (file == "/run/credentials/clusterpilot-links.service/endpoints.json" ||
		file == "/run/credentials/clusterpilot-link-local.service/endpoints.json") && fi.Mode().Perm() == 0440
	if fi.Mode().Perm()&0077 != 0 && !aclInventory {
		return nil, unavailable
	}
	return os.ReadFile(file)
}
func exclusive(path string, b []byte) error {
	f, err := os.OpenFile(path, os.O_WRONLY|os.O_CREATE|os.O_EXCL, 0600)
	if err != nil {
		return err
	}
	defer f.Close()
	if _, err = f.Write(b); err != nil {
		return err
	}
	return f.Sync()
}
func savePolicy(p mesh.Policy) error {
	if !p.Valid() {
		return unavailable
	}
	raw, _ := json.Marshal(p)
	return saveLocal("order.json", raw)
}
func saveLocal(file string, raw []byte) error {
	dir, err := os.Open(".")
	if err != nil {
		return err
	}
	defer dir.Close()
	tmp, err := os.CreateTemp(".", ".order-")
	if err != nil {
		return err
	}
	defer os.Remove(tmp.Name())
	if _, err = tmp.Write(raw); err == nil {
		err = tmp.Sync()
	}
	if e := tmp.Close(); err == nil {
		err = e
	}
	if err != nil {
		return err
	}
	if err = os.Rename(tmp.Name(), file); err != nil {
		return err
	}
	return dir.Sync()
}

func run(args []string) error {
	if len(args) > 0 {
		switch args[0] {
		case "roster-bootstrap", "roster-propose":
			return proposeRoster(args, os.Stdin, os.Stdout)
		case "roster-prepare", "roster-sync", "roster-local", "roster-inspect", "roster-compare":
			return localRoster(args, post, os.Stdout)
		}
	}
	if len(args) == 1 && (args[0] == "member-keygen" || args[0] == "member-public") {
		return memberKey(args[0] == "member-keygen", os.Stdout)
	}
	if len(args) == 1 && args[0] == "proof" {
		return proof()
	}
	if len(args) == 1 && args[0] == "catalog" {
		var catalog mesh.Catalog
		data, err := io.ReadAll(io.LimitReader(os.Stdin, 8193))
		if err != nil || mesh.Decode(data, &catalog) != nil || !catalog.Valid() {
			return unavailable
		}
		fmt.Println(catalog.Fingerprint())
		return nil
	}
	if len(args) == 1 && args[0] == "init" {
		raw, _ := json.Marshal(mesh.Initial())
		seed := make([]byte, ed25519.SeedSize)
		rand.Read(seed)
		if exclusive("report.seed", seed) != nil || exclusive("order.json", raw) != nil {
			return unavailable
		}
		return nil
	}
	var key ed25519.PrivateKey
	if len(args) == 0 || args[0] != "local" {
		seed, err := readPrivate("report.seed")
		if err != nil || len(seed) != ed25519.SeedSize {
			return unavailable
		}
		key = ed25519.NewKeyFromSeed(seed)
	}
	if len(args) == 1 && args[0] == "public" {
		fmt.Println(base64.StdEncoding.EncodeToString(key.Public().(ed25519.PublicKey)))
		return nil
	}
	live := len(args) == 2 && args[0] == "witness-preview"
	if live || (len(args) == 1 && args[0] == "witness") {
		var c local
		raw, err := readPrivate(filepath.Join(os.Getenv("CREDENTIALS_DIRECTORY"), "endpoints.json"))
		if err != nil || json.Unmarshal(raw, &c) != nil || !c.valid() {
			return unavailable
		}
		var v mesh.Inventory
		if live {
			var catalog mesh.Catalog
			data, err := io.ReadAll(io.LimitReader(os.Stdin, 8193))
			if err != nil || mesh.Decode(data, &catalog) != nil || !catalog.Valid() ||
				!previewInventory(args[1], catalog.Fingerprint(), &v) {
				return unavailable
			}
		} else {
			input, err := io.ReadAll(io.LimitReader(os.Stdin, 7900))
			if err != nil || len(input) >= 7900 || mesh.Decode(input, &v) != nil {
				return unavailable
			}
		}
		w, ok := v.Sign(c.Node, key, time.Now())
		if !ok {
			return unavailable
		}
		return json.NewEncoder(os.Stdout).Encode(w)
	}
	if len(args) != 2 || !filepath.IsAbs(args[1]) || (args[0] != "serve" && args[0] != "inspect" && args[0] != "local") {
		return unavailable
	}
	var c local
	var p mesh.Policy
	cfg, err := readPrivate(filepath.Join(os.Getenv("CREDENTIALS_DIRECTORY"), "endpoints.json"))
	if err != nil || json.Unmarshal(cfg, &c) != nil || !c.valid() {
		return unavailable
	}
	cli := newCLI(args[1], portals[c.Node])
	if args[0] == "local" {
		return serveLocal(c, cli)
	}
	raw, err := readPrivate("order.json")
	if err != nil || mesh.Decode(raw, &p) != nil || !p.Valid() {
		return unavailable
	}
	physical, err := physicalSetup(c, args[0] == "serve")
	if err != nil {
		return err
	}
	if args[0] == "inspect" {
		printReport(observeWithPhysical(c.Node, p, c.contacts(), addresses, cli, false, physical))
		return nil
	}
	var online bool
	for {
		start := time.Now()
		var r mesh.Report
		if c.Node == "Mac" {
			r = observeWithPhysical(c.Node, p, c.contacts(), addresses, cli, true, physical)
		} else {
			var ok bool
			if r, ok = localObservation(c, p); !ok {
				// No service response. Let previous evidence expire.
				if online {
					fmt.Println("local observations unavailable")
				}
				online = false
				time.Sleep(10 * time.Second)
				continue
			}
		}
		r.At = start.UnixMilli()
		if r.Node == mesh.Pilot().AdmissionSource() {
			r.Admission = admissionProof(time.Now())
		}
		next, ok := syncOrder(r, key, post, savePolicy)
		if ok != online {
			fmt.Printf("node=%s reporting=%t revision=%d\n", c.Node, ok, next.Revision)
			online = ok
		}
		// Confirm a freshly persisted policy immediately. On loss of A, continue
		// reconciling local links with the last known version on the normal cadence.
		delay := 20 * time.Second
		if next != p {
			p = next
			delay = 2 * time.Second
		}
		time.Sleep(delay)
	}
}

func main() {
	if run(os.Args[1:]) != nil {
		fmt.Fprintln(os.Stderr, unavailable)
		os.Exit(1)
	}
}
