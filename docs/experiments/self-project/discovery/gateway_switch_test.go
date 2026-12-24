// Run in an isolated copy of deploy/web. Neither release touches a live site.
package main

import (
	"bytes"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"testing"
	"time"
)

func TestOneGateway(t *testing.T) {
	h := makeNet(t)
	g := h.g
	testFleet(t, g)
	binary, err := os.ReadFile(g.fleet.reader.binary)
	if err != nil {
		t.Fatal(err)
	}
	tmp := t.TempDir()
	site := filepath.Join(tmp, "current")
	for _, version := range []string{"v1", "v2"} {
		root := filepath.Join(tmp, version)
		if os.MkdirAll(filepath.Join(root, "public", "static"), 0755) != nil ||
			os.WriteFile(filepath.Join(root, "public", "static", "cognition.js"), []byte(version), 0644) != nil ||
			os.WriteFile(filepath.Join(root, "clusterpilot-services"), binary, 0755) != nil {
			t.Fatal("prepare")
		}
	}
	activate := func(version string) {
		if os.Symlink(filepath.Join(tmp, version), site+".next") != nil || os.Rename(site+".next", site) != nil {
			t.Fatal("activate")
		}
	}
	activate("v1")
	// The startup directory still points at v1 after the link switches.
	initial, err := filepath.EvalSymlinks(site)
	if err != nil {
		t.Fatal(err)
	}
	g.assets = os.DirFS(filepath.Join(initial, "public"))
	get := func(want string) {
		r := httptest.NewRequest(http.MethodGet, origin+"/static/cognition.js", nil)
		r.URL.Scheme, r.URL.Host = "", ""
		r.AddCookie(&http.Cookie{Name: sessionName, Value: h.login})
		w := httptest.NewRecorder()
		g.ServeHTTP(w, r)
		if w.Code != 200 || w.Body.String() != want {
			t.Fatalf("expected %s, got %s", want, w.Body.String())
		}
	}
	reader := &g.fleet.reader
	reader.stop()
	reader.binary = filepath.Join(site, "clusterpilot-services")
	view := func() []byte { return []byte(h.call(t, "/api/cognition", `"workspace"`, h.login, origin, 200)) }
	old := view()
	get("v1")
	oldpid := reader.cmd.Process.Pid
	activate("v2")
	get("v1")
	if !bytes.Equal(old, view()) || reader.cmd.Process.Pid != oldpid {
		t.Fatal("the control must still use the original worker and inventory")
	}
	t.Log("link alone: old site and old worker still served the request")
	g.assets = os.DirFS(filepath.Join(site, "public"))
	for i, version := range []string{"v2", "v1", "v2", "v1"} {
		activate(version)
		prev := reader.cmd.Process.Pid
		// Simulate release notification at the reader's request boundary.
		reader.mu.Lock()
		reader.stop()
		reader.mu.Unlock()
		if before := view(); !bytes.Equal(old, before) || prev == reader.cmd.Process.Pid {
			t.Fatal("worker or snapshot")
		}
		get(version)
		at := time.Now()
		for id := range h.keys {
			if _, ok := g.network.receive(h.packet(id, at), at); !ok {
				t.Fatal("report rejected", id)
			}
		}
		nodes := g.network.view(at).Nodes
		if len(nodes) != 4 {
			t.Fatal("expected four signed observations")
		}
		for _, obs := range nodes {
			if obs.Observed != at.UnixMilli() || obs.State != "applied" {
				t.Fatal("missing new report", obs.Node)
			}
		}
		if !g.sessions.valid(h.login, at) {
			t.Fatal("session interrupted")
		}
		t.Logf("pass %d %s: same login, new worker, same 4 inventories, four fresh signed observations", i+1, version)
	}
}
