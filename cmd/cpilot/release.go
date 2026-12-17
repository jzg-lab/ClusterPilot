package main

import (
	"crypto/ed25519"
	"crypto/rand"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"runtime"
	"strconv"
	"strings"
	"time"
)

var payload = []string{"cpilot", "clusterpilot-network", "easytier-core", "easytier-cli", "GUIDE.txt", "NOTICE.txt"}

const signatureDomain = "clusterpilot node release v1\x00"
const manifestFile = "release.json"

type manifest struct {
	Serial   uint64
	Platform string
	Files    map[string]string
}
type signed struct {
	Manifest  manifest
	Public    []byte
	Signature []byte
}

type installation struct {
	Pin      string
	Highest  uint64
	Active   string
	Previous string
	Removed  bool
}

func sha(data []byte) string { return fmt.Sprintf("%x", sha256.Sum256(data)) }
func platform() string       { return runtime.GOOS + "-" + runtime.GOARCH }

func generateSigningKey(path string) (report, error) {
	pub, key, err := ed25519.GenerateKey(rand.Reader)
	if err != nil {
		return nil, err
	}
	if err = publish(path, key.Seed()); err != nil {
		return nil, err
	}
	return report{"pin": sha(pub)}, nil
}

func signRelease(dir, seed, serial, osArch string) (report, error) {
	key, err := readFile(seed, 32)
	st, e := os.Lstat(seed)
	if err != nil || e != nil || len(key) != 32 || st.Mode().Perm()&0077 != 0 {
		return nil, errors.New("private signing seed required")
	}
	sk := ed25519.NewKeyFromSeed(key)
	n, err := strconv.ParseUint(serial, 10, 63)
	if err != nil || n == 0 {
		return nil, errors.New("positive release number required")
	}
	m := manifest{Serial: n, Platform: osArch, Files: make(map[string]string)}
	for _, file := range payload {
		data, err := readFile(filepath.Join(dir, file), 64<<20)
		if err != nil || len(data) == 0 {
			return nil, errors.New("missing payload: " + file)
		}
		m.Files[file] = sha(data)
	}
	key = sk.Public().(ed25519.PublicKey)
	raw, _ := json.Marshal(m)
	b, _ := json.Marshal(signed{m, key, ed25519.Sign(sk, append([]byte(signatureDomain), raw...))})
	if err = publish(filepath.Join(dir, manifestFile), b); err != nil {
		return nil, err
	}
	return report{"pin": sha(key), "serial": n, "platform": osArch, "installer_sha256": m.Files["cpilot"], "manifest_sha256": sha(b)}, nil
}

// Source is untrusted. Paths are fixed locally and each file is staged
// directly from the same bytes that were verified, before any execution.
func verifyRelease(dir, pin, target string) (manifest, error) {
	var release signed
	data, err := readFile(filepath.Join(dir, manifestFile), 16384)
	if err != nil || decode(data, &release) != nil {
		return manifest{}, errors.New("invalid release envelope")
	}
	m := release.Manifest
	raw, _ := json.Marshal(m)
	if m.Platform != platform() || m.Serial == 0 || len(m.Files) != len(payload) ||
		len(release.Public) != ed25519.PublicKeySize || pin != sha(release.Public) ||
		!ed25519.Verify(release.Public, append([]byte(signatureDomain), raw...), release.Signature) {
		return manifest{}, errors.New("untrusted release signature, platform or manifest")
	}
	for _, name := range payload {
		path := filepath.Join(dir, name)
		src, err := readFile(path, 64<<20)
		if err != nil || len(src) == 0 || sha(src) != m.Files[name] {
			return manifest{}, errors.New("invalid release file: " + name)
		}
		mode := os.FileMode(0700)
		if strings.HasSuffix(name, ".txt") {
			mode = 0600
		}
		if target != "" {
			if err = write(filepath.Join(target, name), src, mode); err != nil {
				return manifest{}, err
			}
		} else if st, e := os.Stat(path); e != nil || st.Mode().Perm()&mode != mode || st.Mode().Perm()&0022 != 0 {
			return manifest{}, errors.New("unexpected package permissions: " + name)
		}
	}
	if target != "" {
		err = write(filepath.Join(target, manifestFile), data, 0600)
	}
	return m, err
}

func validRelease(id string) bool {
	if len(id) != 64 {
		return false
	}
	_, err := hex.DecodeString(id)
	return err == nil
}
func (a app) metadata() (installation, error) {
	var i installation
	if privateDir(a.root) != nil || privateDir(a.path("releases")) != nil ||
		load(a.path("install.json"), &i) != nil || !validRelease(i.Pin) ||
		!validRelease(i.Active) || (i.Previous != "" && !validRelease(i.Previous)) || i.Highest == 0 {
		return i, errors.New("invalid installation")
	}
	return i, nil
}

func (a app) at(id string) app { return app{a.root, a.path("releases", id)} }

func (a app) check(pin string) (manifest, error) {
	if privateDir(a.bin) != nil {
		return manifest{}, errors.New("release directory unavailable")
	}
	m, err := verifyRelease(a.bin, pin, "")
	if err != nil {
		return manifest{}, err
	}
	if releaseID(m) != filepath.Base(a.bin) {
		return manifest{}, errors.New("release identity differs")
	}
	return m, nil
}

func releaseID(m manifest) string {
	raw, _ := json.Marshal(m)
	return sha(raw)
}
func (a app) link(id string) error {
	if !validRelease(id) {
		return errors.New("invalid release reference")
	}
	tmp := a.path(".current-next")
	if err := os.Remove(tmp); err != nil && !os.IsNotExist(err) {
		return err
	}
	if err := os.Symlink(filepath.Join("releases", id), tmp); err != nil {
		return err
	}
	if err := os.Rename(tmp, a.path("current")); err != nil {
		return err
	}
	return syncDir(a.root)
}
func (a app) stage(src, pin string) (manifest, error) {
	var empty manifest
	staging, err := os.MkdirTemp(a.path("releases"), ".new-")
	if err != nil {
		return empty, err
	}
	defer os.RemoveAll(staging)
	m, err := verifyRelease(src, pin, staging)
	if err != nil {
		return empty, err
	}
	// Signed executables must actually run on this OS. No new code is
	// invoked until the entire bundle passes authenticity checks.
	if err = (app{a.root, staging}).selfTest(); err != nil {
		return empty, err
	}
	target := a.at(releaseID(m))
	if exists(target.bin) {
		if _, err = target.check(pin); err == nil {
			return m, nil
		}
		// Keep the damaged copy until the clean copy has been committed.
		old, err := os.MkdirTemp(a.path("releases"), ".damaged-")
		if err != nil {
			return empty, err
		}
		if err = os.Rename(target.bin, filepath.Join(old, "copy")); err != nil {
			return empty, err
		}
		if err = os.Rename(staging, target.bin); err != nil {
			_ = os.Rename(filepath.Join(old, "copy"), target.bin)
			return empty, err
		}
		_ = os.RemoveAll(old)
	} else if err = os.Rename(staging, target.bin); err != nil {
		return empty, err
	}
	return m, syncDir(a.path("releases"))
}

func install(src, root, pin string) (report, error) {
	if !filepath.IsAbs(root) || !validRelease(pin) {
		return nil, errors.New("install requires absolute destination and trusted SHA-256 pin")
	}
	root = filepath.Clean(root)
	a := app{root: root}
	if exists(root) {
		info, err := a.metadata()
		if err != nil || info.Pin != pin {
			return nil, errors.New("existing directory is not a matching installation")
		}
		return a.maintenance("repair", src)
	}
	if err := os.Mkdir(root, 0700); err != nil {
		return nil, err
	}
	ok := false
	defer func() {
		if !ok {
			os.RemoveAll(root)
		}
	}()
	if err := os.Mkdir(a.path("releases"), 0700); err != nil {
		return nil, err
	}
	m, err := a.stage(src, pin)
	if err != nil {
		return nil, err
	}
	i := installation{Pin: pin, Highest: m.Serial, Active: releaseID(m)}
	if err = a.link(i.Active); err != nil {
		return nil, err
	}
	if err = os.Symlink("current/cpilot", a.path("cpilot")); err != nil {
		return nil, err
	}
	if err = save(a.path("install.json"), i); err != nil {
		return nil, err
	}
	ok = true
	r := report{"state": "installed", "release": m.Serial, "platform": m.Platform}
	return r, a.audit("install", r)
}

// install.json is the commit record. Roll back a switch interrupted before
// its health check completed. Never touch the device's signed decision store.
func (a app) recoverLink(info installation) error {
	if info.Removed {
		return nil
	}
	actual, err := os.Readlink(a.path("current"))
	if err == nil && actual == filepath.Join("releases", info.Active) {
		return nil
	}
	if _, err = a.at(info.Active).check(info.Pin); err != nil {
		return err
	}
	return a.link(info.Active)
}

func (a app) maintenance(action, src string) (report, error) {
	f, err := lock(a.path("admin.lock"))
	if err != nil {
		return nil, err
	}
	defer f.Close()
	i, err := a.metadata()
	if err != nil {
		return nil, err
	}
	if a.bin != "" && (filepath.Base(a.bin) != i.Active || i.Removed) {
		return nil, errors.New("use the active executable for maintenance")
	}
	if err = a.recoverLink(i); err != nil && action != "repair" {
		return nil, err
	}
	running, err := a.running()
	if err != nil {
		return nil, err
	}
	if action == "uninstall" {
		if running {
			return nil, errors.New("stop the supervised service before uninstall")
		}
		// Do not discard the only installed cleanup tool while a crashed
		// native supervisor may still own an interface or a kernel filter.
		service, e := lock(a.path("service.lock"))
		if e != nil {
			return nil, e
		}
		defer service.Close()
		if e = a.confirmNativeFilterStopped(); e != nil {
			return nil, e
		}
		return a.remove(i)
	}
	var m manifest
	switch action {
	case "rollback":
		if i.Previous == "" {
			return nil, errors.New("no verified previous version")
		}
		m, err = a.at(i.Previous).check(i.Pin)
	case "upgrade", "repair":
		m, err = verifyRelease(src, i.Pin, "")
		if err != nil {
			return nil, err
		}
		if action == "repair" && releaseID(m) != i.Active {
			return nil, errors.New("repair requires the exact current release")
		}
		if action == "upgrade" && m.Serial <= i.Highest && releaseID(m) != i.Active && releaseID(m) != i.Previous {
			return nil, errors.New("refusing stale or conflicting release")
		}
		if action == "upgrade" && releaseID(m) == i.Previous && m.Serial < i.Highest {
			return nil, errors.New("use explicit rollback")
		}
		expected := releaseID(m)
		m, err = a.stage(src, i.Pin)
		if err == nil && releaseID(m) != expected {
			return nil, errors.New("release changed while preparing the update")
		}
	default:
		return nil, errors.New("unknown maintenance operation")
	}
	if err != nil {
		return nil, err
	}
	id := releaseID(m)
	next := i
	if i.Active != id {
		next.Previous = i.Active
		next.Active = id
	}
	if m.Serial > i.Highest {
		next.Highest = m.Serial
	}
	next.Removed = false
	if !exists(a.path("cpilot")) {
		if err = os.Symlink("current/cpilot", a.path("cpilot")); err != nil {
			return nil, err
		}
	}
	if err = a.link(id); err != nil {
		return nil, err
	}
	if running {
		err = a.waitHealthy(id, 30*time.Second)
	}
	if err == nil {
		err = save(a.path("install.json"), next)
	}
	if err != nil {
		if restore := a.link(i.Active); restore != nil {
			return nil, fmt.Errorf("switch failed, restore previous link: %w", restore)
		}
		if running && a.waitHealthy(i.Active, 30*time.Second) != nil {
			return nil, errors.New("previous release selected, local health unconfirmed")
		}
		_ = a.audit("recovered", report{"rejected_serial": m.Serial})
		return nil, errors.New("switch failed, restored previous release")
	}
	result := report{"release": m.Serial, "state": "installed", "switched": id != i.Active, "running": running, "high_water": next.Highest}
	return result, a.audit(action, result)
}

func (a app) remove(i installation) (report, error) {
	// Keep the trust anchor, history including removals, and local identity.
	// Never recurse over an operator-supplied installation directory.
	entries, err := os.ReadDir(a.path("releases"))
	if err != nil {
		return nil, err
	}
	i.Removed = true
	if err = save(a.path("install.json"), i); err != nil {
		return nil, err
	}
	for _, item := range entries {
		if !validRelease(item.Name()) || !item.IsDir() {
			continue
		}
		dir := a.path("releases", item.Name())
		for _, name := range append([]string{manifestFile}, payload...) {
			if e := os.Remove(filepath.Join(dir, name)); e != nil && !os.IsNotExist(e) {
				return nil, e
			}
		}
		if e := os.Remove(dir); e != nil {
			return nil, errors.New("unexpected contents in release directory, retained")
		}
	}
	for _, name := range []string{"current", "cpilot"} {
		if err = os.Remove(a.path(name)); err != nil && !os.IsNotExist(err) {
			return nil, err
		}
	}
	r := report{"state": "uninstalled", "identity_retained": true, "network_revocation_proven": false}
	return r, a.audit("uninstall", r)
}
