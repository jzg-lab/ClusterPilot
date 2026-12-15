// Package a signed node without executing its binaries or copying host metadata.
// This command is independent of the target platform and holds no signing key.
package main

import (
	"archive/tar"
	"bytes"
	"compress/gzip"
	"crypto/ed25519"
	"crypto/sha256"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os"
	"path/filepath"
)

const root = "clusterpilot-node/"

var payload = [...]string{"cpilot", "clusterpilot-network", "easytier-core", "easytier-cli", "GUIDE.txt", "NOTICE.txt"}

type envelope struct {
	Manifest struct {
		Serial   uint64
		Platform string
		Files    map[string]string
	}
	Public, Signature []byte
}

func digest(data []byte) string { return fmt.Sprintf("%x", sha256.Sum256(data)) }

func read(dir, name string, limit int64) ([]byte, error) {
	path := filepath.Join(dir, name)
	st, err := os.Lstat(path)
	if err != nil || !st.Mode().IsRegular() || st.Size() <= 0 || st.Size() > limit {
		return nil, fmt.Errorf("invalid release file %s", name)
	}
	f, err := os.Open(path)
	if err != nil {
		return nil, err
	}
	defer f.Close()
	if current, err := f.Stat(); err != nil || !os.SameFile(st, current) {
		return nil, errors.New("release file changed")
	}
	raw, err := io.ReadAll(io.LimitReader(f, limit+1))
	if err != nil || int64(len(raw)) != st.Size() {
		return nil, errors.New("incomplete release file")
	}
	return raw, nil
}

func pack(out io.Writer, dir, pin, platform, serial string) error {
	raw, err := read(dir, "release.json", 16384)
	if err != nil {
		return err
	}
	var release envelope
	if err = json.Unmarshal(raw, &release); err != nil {
		return err
	}
	canonical, _ := json.Marshal(release)
	payloadJSON, _ := json.Marshal(release.Manifest)
	if !bytes.Equal(raw, canonical) || len(release.Public) != ed25519.PublicKeySize ||
		digest(release.Public) != pin || release.Manifest.Platform != platform ||
		release.Manifest.Serial == 0 || fmt.Sprint(release.Manifest.Serial) != serial ||
		len(release.Manifest.Files) != len(payload) ||
		!ed25519.Verify(release.Public, append([]byte("clusterpilot node release v1\x00"), payloadJSON...), release.Signature) {
		return errors.New("unexpected node signature, platform, serial or manifest")
	}
	gz := gzip.NewWriter(out)
	tw := tar.NewWriter(gz)
	// Do not inherit file owners, timestamps, ACLs, xattrs or extra files.
	if err = tw.WriteHeader(&tar.Header{Name: root, Typeflag: tar.TypeDir, Mode: 0700, Format: tar.FormatUSTAR}); err != nil {
		return err
	}
	add := func(name string, mode int64, data []byte) error {
		h := tar.Header{Name: root + name, Typeflag: tar.TypeReg, Mode: mode, Size: int64(len(data)), Format: tar.FormatUSTAR}
		if err := tw.WriteHeader(&h); err != nil {
			return err
		}
		_, err := tw.Write(data)
		return err
	}
	for _, name := range payload {
		src, err := read(dir, name, 64<<20)
		if err != nil {
			return err
		}
		if digest(src) != release.Manifest.Files[name] {
			return fmt.Errorf("untrusted file %s", name)
		}
		mode := int64(0700)
		if filepath.Ext(name) == ".txt" {
			mode = 0600
		}
		if err = add(name, mode, src); err != nil {
			return err
		}
	}
	if err = add("release.json", 0600, raw); err != nil {
		return err
	}
	if err = tw.Close(); err != nil {
		return err
	}
	return gz.Close()
}

func publish(dir, pin, platform, serial, dest string) error {
	f, err := os.CreateTemp(filepath.Dir(dest), ".node-*.tmp")
	if err != nil {
		return err
	}
	defer os.Remove(f.Name())
	err = pack(f, dir, pin, platform, serial)
	if closeErr := f.Close(); err == nil {
		err = closeErr
	}
	if err != nil {
		return err
	}
	// Atomic publication without overwriting an existing release.
	return os.Link(f.Name(), dest)
}

func main() {
	if len(os.Args) != 6 {
		fmt.Fprintln(os.Stderr, "usage: pack SIGNED_DIRECTORY PUBLIC_KEY_SHA256 PLATFORM SERIAL NEW_ARCHIVE")
		os.Exit(2)
	}
	if err := publish(os.Args[1], os.Args[2], os.Args[3], os.Args[4], os.Args[5]); err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}
