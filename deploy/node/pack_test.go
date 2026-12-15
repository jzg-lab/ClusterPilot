package main

import (
	"archive/tar"
	"bytes"
	"compress/gzip"
	"crypto/ed25519"
	"crypto/rand"
	"encoding/json"
	"io"
	"os"
	"path/filepath"
	"testing"
	"time"
)

func check(t *testing.T, err error) {
	t.Helper()
	if err != nil {
		t.Fatal(err)
	}
}

func signedDirectory(t *testing.T) (string, string) {
	t.Helper()
	dir := t.TempDir()
	pub, priv, err := ed25519.GenerateKey(rand.Reader)
	check(t, err)
	var e envelope
	e.Manifest.Serial, e.Manifest.Platform = 12, "linux-amd64"
	e.Manifest.Files = make(map[string]string)
	for _, name := range payload {
		data := []byte("signed " + name)
		e.Manifest.Files[name] = digest(data)
		check(t, os.WriteFile(filepath.Join(dir, name), data, 0600))
	}
	raw, err := json.Marshal(e.Manifest)
	check(t, err)
	e.Public = pub
	e.Signature = ed25519.Sign(priv, append([]byte("clusterpilot node release v1\x00"), raw...))
	raw, err = json.Marshal(e)
	check(t, err)
	check(t, os.WriteFile(filepath.Join(dir, "release.json"), raw, 0600))
	return dir, digest(pub)
}

func TestArchiveIncludesOnlySignedFilesAndFixedMetadata(t *testing.T) {
	dir, pin := signedDirectory(t)
	check(t, os.WriteFile(filepath.Join(dir, "build.log"), []byte("private"), 0600))
	var first, second bytes.Buffer
	check(t, pack(&first, dir, pin, "linux-amd64", "12"))
	changed := time.Unix(123456789, 0)
	check(t, os.Chtimes(filepath.Join(dir, "cpilot"), changed, changed))
	check(t, pack(&second, dir, pin, "linux-amd64", "12"))
	if !bytes.Equal(first.Bytes(), second.Bytes()) {
		t.Fatal("metadata altered the archive")
	}
	gz, err := gzip.NewReader(&first)
	check(t, err)
	defer gz.Close()
	if gz.Name != "" || !gz.ModTime.IsZero() || gz.Comment != "" {
		t.Fatal("gzip contains local metadata")
	}
	tr := tar.NewReader(gz)
	for _, name := range []string{"", "cpilot", "clusterpilot-network", "easytier-core", "easytier-cli", "GUIDE.txt", "NOTICE.txt", "release.json"} {
		header, err := tr.Next()
		check(t, err)
		kind, mode := byte(tar.TypeReg), int64(0700)
		if name == "" {
			kind = tar.TypeDir
		}
		if name == "release.json" || filepath.Ext(name) == ".txt" {
			mode = 0600
		}
		if header.Name != root+name || header.Typeflag != kind || header.Mode != mode || header.Uid != 0 || header.Gid != 0 ||
			header.Uname != "" || header.Gname != "" || header.ModTime.Unix() != 0 || len(header.PAXRecords) != 0 {
			t.Fatalf("unexpected metadata for %s: %+v", name, header)
		}
		if name != "" {
			got, err := io.ReadAll(tr)
			check(t, err)
			expected, err := os.ReadFile(filepath.Join(dir, name))
			check(t, err)
			if !bytes.Equal(got, expected) {
				t.Fatalf("payload changed: %s", name)
			}
		}
	}
	if _, err := tr.Next(); err != io.EOF {
		t.Fatalf("unexpected extra entry: %v", err)
	}
}

func TestRejectMismatchedInputBeforePublication(t *testing.T) {
	dir, pin := signedDirectory(t)
	dest := filepath.Join(t.TempDir(), "archive.tar.gz")
	rejected := func(pin, platform, serial string) {
		t.Helper()
		if publish(dir, pin, platform, serial, dest) == nil {
			t.Fatal("published invalid archive")
		}
		entries, err := os.ReadDir(filepath.Dir(dest))
		check(t, err)
		if len(entries) != 0 {
			t.Fatal("left incomplete archive")
		}
	}
	rejected(digest([]byte("another issuer")), "linux-amd64", "12")
	rejected(pin, "darwin-arm64", "12")
	rejected(pin, "linux-amd64", "11")
	file := filepath.Join(dir, "NOTICE.txt")
	check(t, os.WriteFile(file, []byte("changed"), 0600))
	rejected(pin, "linux-amd64", "12")
	check(t, os.Remove(file))
	check(t, os.WriteFile(file+".copy", []byte("signed NOTICE.txt"), 0600))
	check(t, os.Symlink(file+".copy", file))
	rejected(pin, "linux-amd64", "12")
	dir, pin = signedDirectory(t)
	file = filepath.Join(dir, "release.json")
	raw, err := os.ReadFile(file)
	check(t, err)
	var e envelope
	check(t, json.Unmarshal(raw, &e))
	e.Signature[0] ^= 1
	raw, err = json.Marshal(e)
	check(t, err)
	check(t, os.WriteFile(file, raw, 0600))
	rejected(pin, "linux-amd64", "12")
}

func TestPublishNeverOverwrites(t *testing.T) {
	dir, pin := signedDirectory(t)
	dest := filepath.Join(t.TempDir(), "archive.tar.gz")
	check(t, os.WriteFile(dest, []byte("original"), 0600))
	if publish(dir, pin, "linux-amd64", "12", dest) == nil {
		t.Fatal("replaced existing archive")
	}
	data, err := os.ReadFile(dest)
	check(t, err)
	if string(data) != "original" {
		t.Fatal("existing contents changed")
	}
	check(t, os.Remove(dest))
	check(t, publish(dir, pin, "linux-amd64", "12", dest))
}
