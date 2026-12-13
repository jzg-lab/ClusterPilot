// A-only public projection. No network, signer directory or service credentials.
// systemd supplies a snapshot of the verification key as a read-only credential.
package main

import (
	"bytes"
	"encoding/base64"
	"os"
	"path/filepath"
	"syscall"
	"time"

	"clusterpilot/web/internal/admission"
)

const (
	source = "/var/lib/clusterpilot-admission-monitor/current.signed"
	target = "/run/clusterpilot-publication/approved.signed"
	owner  = "/run/clusterpilot-web"
)

func project(pin []byte) bool {
	meta, err := os.Lstat(source)
	if err != nil || !meta.Mode().IsRegular() || meta.Mode().Perm()&0077 != 0 || meta.Size() > admission.MaxBytes || meta.Sys().(*syscall.Stat_t).Uid != 0 {
		return false
	}
	raw, err := os.ReadFile(source)
	if err != nil {
		return false
	}
	record, ok := admission.Parse(raw)
	if !ok || !record.Verify(pin, time.Now()) {
		return false
	}

	// DynamicUser may receive a different group after a web restart.
	dir, err := os.Lstat(owner)
	if err != nil || !dir.IsDir() || dir.Mode().Perm() != 0700 {
		return false
	}
	uid := dir.Sys().(*syscall.Stat_t).Uid
	gid := dir.Sys().(*syscall.Stat_t).Gid
	if uid == 0 || uid != gid || uid == 65534 {
		return false
	}
	if fi, e := os.Lstat(target); e == nil && fi.Mode().IsRegular() && fi.Mode().Perm() == 0640 && fi.Sys().(*syscall.Stat_t).Gid == gid {
		if prev, e := os.ReadFile(target); e == nil && bytes.Equal(raw, prev) {
			return true
		}
	}
	pending, err := os.CreateTemp(filepath.Dir(target), ".public-")
	if err != nil {
		return false
	}
	defer os.Remove(pending.Name())
	defer pending.Close()
	if _, err := pending.Write(raw); err != nil || pending.Chown(0, int(gid)) != nil || pending.Chmod(0640) != nil ||
		pending.Sync() != nil || pending.Close() != nil {
		return false
	}
	return os.Rename(pending.Name(), target) == nil
}

func main() {
	dir := os.Getenv("CREDENTIALS_DIRECTORY")
	if os.Geteuid() != 0 || !filepath.IsAbs(dir) {
		os.Exit(1)
	}
	key, err := os.ReadFile(filepath.Join(dir, "public"))
	if err != nil {
		os.Exit(1)
	}
	pin, err := base64.StdEncoding.DecodeString(string(bytes.TrimSpace(key)))
	if err != nil || !admission.PublicKey(pin) {
		os.Exit(1)
	}
	for {
		if !project(pin) {
			_ = os.Remove(target)
		}
		time.Sleep(3 * time.Second)
	}
}
