package main

// Backups contain data, never firmware, commands or paths to execute. The
// standby uses its own signed binaries, TLS identity, login and storage key.
import (
	"bytes"
	"compress/gzip"
	"context"
	"crypto/aes"
	"crypto/cipher"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"log"
	"maps"
	"os"
	"os/exec"
	"path/filepath"
	"slices"
	"strings"
	"time"
)

const blockSize = 256 << 10
const maxBlocks = 4096

// A single small SQLite update should not resend a whole small workspace.
// Limit the number of round trips as a workspace grows.
func chunkSize(f *os.File) (int, error) {
	info, err := f.Stat()
	if err != nil {
		return 0, err
	}
	if filepath.Ext(f.Name()) == ".sqlite" && info.Size() <= 16<<20 {
		return 16 << 10, nil
	}
	return blockSize, nil
}

var archiveError = errors.New("invalid or incomplete recovery data")

// Files have fixed destinations on the standby. No archived executable, path,
// collector credential, browser session or assistant grant is accepted.
var snapshotFiles = [...]string{"services.sqlite", "project.json", "members.json", "schedule.json", "pi-export.json", "target.sqlite", "graph.sqlite"}

type recoveryManifest struct {
	Version int                 `json:"version"`
	Primary string              `json:"primary"`
	Created int64               `json:"created"`
	Files   map[string][]string `json:"files"`
}

func (m recoveryManifest) valid(primary string) bool {
	if m.Version != 1 || m.Primary != primary || m.Created <= 0 || m.Created > time.Now().Add(time.Minute).UnixMilli() || len(m.Files) > len(snapshotFiles) {
		return false
	}
	for _, name := range snapshotFiles[:3] {
		if len(m.Files[name]) == 0 {
			return false
		}
	}
	if (len(m.Files["graph.sqlite"]) == 0) != (len(m.Files["target.sqlite"]) == 0) {
		return false
	}
	count := 0
	for name, blocks := range m.Files {
		if !slices.Contains(snapshotFiles[:], name) || len(blocks) == 0 {
			return false
		}
		count += len(blocks)
		if count > maxBlocks || filepath.Ext(name) != ".sqlite" && len(blocks) > 64 {
			return false
		}
		for _, id := range blocks {
			if !blockID(id) {
				return false
			}
		}
	}
	return true
}

func blockID(id string) bool {
	if len(id) != 64 {
		return false
	}
	_, err := hex.DecodeString(id)
	return err == nil && strings.ToLower(id) == id
}

func blockDigest(raw []byte) string { return fmt.Sprintf("%x", sha256.Sum256(raw)) }

func compressed(data []byte) ([]byte, error) {
	var b bytes.Buffer
	w := gzip.NewWriter(&b)
	if _, err := w.Write(data); err != nil {
		return nil, err
	}
	if err := w.Close(); err != nil {
		return nil, err
	}
	return b.Bytes(), nil
}

func unpack(id string, packed []byte) ([]byte, error) {
	r, err := gzip.NewReader(bytes.NewReader(packed))
	if err != nil {
		return nil, archiveError
	}
	defer r.Close()
	raw, err := io.ReadAll(io.LimitReader(r, blockSize+1))
	if err != nil || len(raw) == 0 || len(raw) > blockSize || blockDigest(raw) != id {
		return nil, archiveError
	}
	return raw, nil
}

func privateJSON(file string, value any) error {
	raw, err := json.Marshal(value)
	if err != nil {
		return err
	}
	return writePrivate(file, raw)
}

func (reader *cognitionReader) snapshot(ctx context.Context, binary, mode, from, to string) error {
	reader.mu.Lock()
	defer reader.mu.Unlock()
	cmd := exec.CommandContext(ctx, binary, mode, from, to)
	cmd.Env = []string{}
	return cmd.Run()
}
func (b *backupManager) snapshot(ctx context.Context, tmp string) (recoveryManifest, error) {
	f := b.fleet
	m := recoveryManifest{1, b.Primary, time.Now().UnixMilli(), map[string][]string{}}
	if !f.ready() || len(f.reader.args) != 3 {
		return m, archiveError
	}
	dir := f.reader.args[2]
	// Serialize only the snapshot with task intake. The network transfer
	// happens after the local reader lock is released.
	if err := f.reader.snapshot(ctx, f.reader.binary, "--snapshot", filepath.Join(dir, "services.sqlite"), filepath.Join(tmp, "services.sqlite")); err != nil {
		return m, err
	}
	if b.IncludeProject {
		if err := b.project.snapshot(ctx, f.reader.binary, "--snapshot-project", b.project.directory, tmp); err != nil {
			return m, err
		}
	}
	raw, err := os.ReadFile(f.reader.args[1])
	var members []struct {
		Node    string            `json:"node"`
		Profile string            `json:"profile"`
		Until   int64             `json:"until"`
		Units   map[string]uint32 `json:"units"`
		Sources []string          `json:"sources"`
	}
	if err != nil || json.Unmarshal(raw, &members) != nil || len(members) != len(f.members) {
		return m, archiveError
	}
	for i := range members {
		members[i].Until = 0
	}
	if err = privateJSON(filepath.Join(tmp, "members.json"), members); err != nil {
		return m, err
	}
	inputs := map[string]string{"project.json": filepath.Join(f.reader.directory, "project.json"), "schedule.json": filepath.Join(dir, "schedule.json")}
	if b.PiExport != "" {
		inputs["pi-export.json"] = b.PiExport
	}
	for name, file := range inputs {
		data, e := os.ReadFile(file)
		if name == "schedule.json" && errors.Is(e, os.ErrNotExist) {
			continue
		}
		if e != nil || !json.Valid(data) || len(data) > 16<<20 {
			return m, archiveError
		}
		if e = writePrivate(filepath.Join(tmp, name), data); e != nil {
			return m, e
		}
	}
	if !f.ready() {
		return m, archiveError
	}
	return m, nil
}

func (m *recoveryManifest) index(dir string) error {
	count := 0
	for _, name := range snapshotFiles {
		file, err := os.Open(filepath.Join(dir, name))
		if errors.Is(err, os.ErrNotExist) {
			continue
		}
		if err != nil {
			return err
		}
		defer file.Close()
		size, e := chunkSize(file)
		if e != nil {
			return e
		}
		buf := make([]byte, size)
		for {
			n, e := io.ReadFull(file, buf)
			if e == io.EOF {
				break
			}
			if e != nil && e != io.ErrUnexpectedEOF {
				return e
			}
			count++
			if count > maxBlocks {
				return archiveError
			}
			m.Files[name] = append(m.Files[name], blockDigest(buf[:n]))
			if e == io.ErrUnexpectedEOF {
				break
			}
		}
	}
	if !m.valid(m.Primary) {
		return archiveError
	}
	return nil
}

type vault struct {
	dir, primary, binary string
	aead                 cipher.AEAD
	verified             time.Time
}

func openVault(dir, primary, binary, key string) (*vault, error) {
	raw, err := hex.DecodeString(key)
	if err != nil || len(raw) != 32 || !filepath.IsAbs(dir) || !filepath.IsAbs(binary) {
		return nil, archiveError
	}
	c, err := aes.NewCipher(raw)
	if err != nil {
		return nil, err
	}
	aead, err := cipher.NewGCMWithRandomNonce(c)
	if err != nil {
		return nil, err
	}
	for _, p := range []string{dir, filepath.Join(dir, "chunks"), filepath.Join(dir, "versions")} {
		if err = os.MkdirAll(p, 0700); err != nil {
			return nil, err
		}
		info, e := os.Lstat(p)
		if e != nil || !info.IsDir() || info.Mode().Perm()&0077 != 0 {
			return nil, archiveError
		}
	}
	v := &vault{dir: dir, primary: primary, binary: binary, aead: aead}
	// A mistyped storage key must never make existing chunks look missing
	// and overwrite the only readable copies with a different key.
	const marker = "vault-v1"
	if _, err := os.Lstat(filepath.Join(dir, marker)); errors.Is(err, os.ErrNotExist) {
		for _, sub := range []string{"chunks", "versions"} {
			files, err := os.ReadDir(filepath.Join(dir, sub))
			if err != nil || len(files) > 0 {
				return nil, archiveError
			}
		}
		if err = v.seal(marker, []byte(primary)); err != nil {
			return nil, err
		}
	}
	if raw, err := v.read(marker); err != nil || string(raw) != primary {
		return nil, archiveError
	}
	return v, nil
}

func (v *vault) seal(name string, data []byte) error {
	return writePrivate(filepath.Join(v.dir, name), v.aead.Seal(nil, nil, data, []byte(v.primary+"/"+name)))
}
func (v *vault) read(name string) ([]byte, error) {
	data, err := os.ReadFile(filepath.Join(v.dir, name))
	if err != nil || len(data) > 1<<20 {
		return nil, archiveError
	}
	return v.aead.Open(nil, nil, data, []byte(v.primary+"/"+name))
}
func (v *vault) chunk(id string) ([]byte, error) {
	data, err := v.read("chunks/" + id)
	if err != nil {
		return nil, err
	}
	return unpack(id, data)
}

func (v *vault) load(id string) (recoveryManifest, error) {
	var m recoveryManifest
	data, err := v.read("versions/" + id)
	if err != nil || json.Unmarshal(data, &m) != nil || !m.valid(v.primary) || versionID(m.Created) != id {
		return m, archiveError
	}
	return m, nil
}
func versionID(t int64) string { return fmt.Sprintf("%019d", t) }

func (v *vault) versions() ([]string, error) {
	files, err := os.ReadDir(filepath.Join(v.dir, "versions"))
	var ids []string
	for _, file := range files {
		if file.Type().IsRegular() && len(file.Name()) == 19 && !strings.HasPrefix(file.Name(), ".") {
			ids = append(ids, file.Name())
		}
	}
	slices.Reverse(ids)
	return ids, err
}

type recovered struct {
	dir    string
	at     int64
	reader cognitionReader
}

func (r *recovered) close() {
	r.reader.stop()
	_ = os.RemoveAll(r.dir)
}

// Read into a fresh private directory and open the actual product reader
// before exposing anything. A failed drill never replaces a working copy.
func (v *vault) restore(m recoveryManifest) (*recovered, error) {
	tmp, err := os.MkdirTemp(v.dir, ".unpack-")
	if err != nil {
		return nil, err
	}
	ok := false
	r := &recovered{dir: tmp, at: m.Created}
	defer func() {
		if !ok {
			r.close()
		}
	}()
	if !m.valid(v.primary) {
		return nil, archiveError
	}
	for name, ids := range m.Files {
		f, e := os.OpenFile(filepath.Join(tmp, name), os.O_CREATE|os.O_EXCL|os.O_WRONLY, 0600)
		if e != nil {
			return nil, e
		}
		for _, id := range ids {
			raw, err := v.chunk(id)
			if err != nil {
				f.Close()
				return nil, err
			}
			if _, err = f.Write(raw); err != nil {
				f.Close()
				return nil, err
			}
		}
		if e = f.Close(); e != nil {
			return nil, e
		}
	}
	r.reader.binary = v.binary
	r.reader.directory = tmp
	r.reader.args = []string{"--fleet", filepath.Join(tmp, "members.json"), tmp}
	var status struct{ Inventories []struct{ Until int64 } }
	body := r.reader.read([]byte("{\"owner\":\"workspace\"}\n"))
	if json.Unmarshal(body, &status) != nil || len(status.Inventories) == 0 {
		return nil, archiveError
	}
	for _, row := range status.Inventories {
		if row.Until != 0 {
			return nil, archiveError
		}
	}
	ok = true
	return r, nil
}

func (v *vault) latest() (*recovered, error) {
	ids, err := v.versions()
	if err != nil {
		return nil, err
	}
	for _, id := range ids {
		m, e := v.load(id)
		if e == nil {
			if r, e := v.restore(m); e == nil {
				return r, nil
			}
		}
	}
	return nil, archiveError
}

// Offline recovery uses a newly allocated private directory. Never overwrite
// the live database, program paths or authorization files.
func (v *vault) export() (string, int64, error) {
	r, err := v.latest()
	if err != nil {
		return "", 0, err
	}
	defer r.close()
	r.reader.stop()
	dest, err := os.MkdirTemp(v.dir, "restored-")
	if err != nil {
		return "", 0, err
	}
	output := filepath.Join(dest, "data")
	if err = os.Rename(r.dir, output); err != nil {
		_ = os.Remove(dest)
		return "", 0, err
	}
	return output, r.at, nil
}

func (v *vault) commit(m recoveryManifest) error {
	now := time.Now()
	if !m.valid(v.primary) || time.UnixMilli(m.Created).Before(now.Add(-30*time.Minute)) {
		return archiveError
	}
	ids, err := v.versions()
	id := versionID(m.Created)
	if err != nil || len(ids) > 0 && id <= ids[0] {
		return archiveError
	}
	// Identical data already passed the real reader. Check every sealed
	// block, but avoid unpacking a second database on an idle standby.
	reuse := false
	if len(ids) > 0 && now.Sub(v.verified) < 24*time.Hour {
		last, e := v.load(ids[0])
		reuse = e == nil && maps.EqualFunc(last.Files, m.Files, slices.Equal[[]string])
	}
	if reuse {
		for _, blocks := range m.Files {
			for _, key := range blocks {
				if _, e := v.read("chunks/" + key); e != nil {
					return e
				}
			}
		}
	} else {
		r, err := v.restore(m)
		if err != nil {
			return err
		}
		r.close()
	}
	data, err := json.Marshal(m)
	if err != nil {
		return err
	}
	if err = v.seal("versions/"+id, data); err != nil {
		return err
	}
	if !reuse {
		v.verified = now
	}
	if err = v.prune(now); err != nil {
		log.Print("backup committed; retention cleanup paused, inspect vault")
	}
	return nil
}

// Keep at least two generations, even after a long outage. Discard aged
// unreferenced chunks only after validating all remaining manifests.
func (v *vault) prune(now time.Time) error {
	ids, err := v.versions()
	if err != nil {
		return err
	}
	keep := map[string]bool{}
	var expired []string
	for i, id := range ids {
		m, e := v.load(id)
		if e != nil {
			return e
		}
		if i >= 2 && time.UnixMilli(m.Created).Before(now.Add(-7*24*time.Hour)) {
			expired = append(expired, id)
			continue
		}
		for _, file := range m.Files {
			for _, key := range file {
				keep[key] = true
			}
		}
	}
	for _, id := range expired {
		if err = os.Remove(filepath.Join(v.dir, "versions", id)); err != nil {
			return err
		}
	}
	entries, err := os.ReadDir(filepath.Join(v.dir, "chunks"))
	if err != nil {
		return err
	}
	for _, entry := range entries {
		if !blockID(entry.Name()) || keep[entry.Name()] {
			continue
		}
		info, e := entry.Info()
		if e != nil {
			return e
		}
		if info.ModTime().Before(now.Add(-time.Hour)) {
			if e = os.Remove(filepath.Join(v.dir, "chunks", entry.Name())); e != nil {
				return e
			}
		}
	}
	return nil
}
