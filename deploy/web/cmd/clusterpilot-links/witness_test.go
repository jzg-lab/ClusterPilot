package main

import (
	"clusterpilot/web/mesh"
	"crypto/ed25519"
	"encoding/json"
	"io"
	"os"
	"strings"
	"testing"
	"time"
)

// Exercise the offline command with throwaway state only. No real device
// identity, service, EasyTier process or credentials directory is needed.
func TestOfflineWitness(t *testing.T) {
	t.Chdir(t.TempDir())
	t.Setenv("CREDENTIALS_DIRECTORY", ".")
	if err := run([]string{"init"}); err != nil {
		t.Fatal(err)
	}
	seed, err := readPrivate("report.seed")
	if err != nil {
		t.Fatal(err)
	}
	key := ed25519.NewKeyFromSeed(seed).Public().(ed25519.PublicKey)
	conf, _ := json.Marshal(local{Node: "C", HongKong: "192.0.2.1", Turkey: "192.0.2.2"})
	if err := os.WriteFile("endpoints.json", conf, 0600); err != nil {
		t.Fatal(err)
	}
	invoke := func(name, data string, ok bool) string {
		t.Helper()
		input, w, err := os.Pipe()
		if err != nil {
			t.Fatal(err)
		}
		defer input.Close()
		result, out, err := os.Pipe()
		if err != nil {
			t.Fatal(err)
		}
		defer result.Close()
		in, stdout := os.Stdin, os.Stdout
		defer func() { os.Stdin, os.Stdout = in, stdout }()
		os.Stdin, os.Stdout = input, out
		if _, err := io.WriteString(w, data); err != nil {
			t.Fatal(err)
		}
		w.Close()
		err = run([]string{name})
		out.Close()
		raw, e := io.ReadAll(result)
		if e != nil || (err == nil) != ok || !ok && len(raw) > 0 {
			t.Fatal("unexpected response", name, err)
		}
		return strings.TrimSpace(string(raw))
	}
	cat := mesh.Catalog{Generation: 1, Domains: map[string]string{"C": "tokyo", "Mac": "home", "B": "hk", "A": "mgmt"}, Items: []mesh.Resource{}}
	raw, _ := json.Marshal(cat)
	if invoke("catalog", string(raw)+"\n", true) != cat.Fingerprint() {
		t.Fatal("digest")
	}
	invoke("catalog", "{}", false)
	now := time.Now()
	v := mesh.Inventory{Node: "C", Catalog: cat.Fingerprint(), Observed: now.UnixMilli(), Accepted: []string{}, Unsettled: []string{}, Verified: map[string]string{}}
	raw, _ = json.Marshal(v)
	var w mesh.Witness
	if mesh.Decode([]byte(invoke("witness", string(raw), true)), &w) != nil || !w.Verify("C", cat.Fingerprint(), key, now) || w.Verify("C", cat.Fingerprint(), key, now.Add(mesh.Fresh)) {
		t.Fatal("bad witness")
	}
	invoke("witness", string(raw)+"{}", false)
	v.Node = "A"
	raw, _ = json.Marshal(v)
	invoke("witness", string(raw), false)
	v.Node = "C"
	v.Observed = now.Add(-mesh.Fresh).UnixMilli()
	raw, _ = json.Marshal(v)
	invoke("witness", string(raw), false)
}
