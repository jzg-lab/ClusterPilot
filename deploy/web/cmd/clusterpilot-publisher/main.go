// clusterpilot-publisher runs as a user LaunchAgent. It does not run a
// listener, take a default route, sign memberships, or grant business reads.
package main

import (
	"bytes"
	"context"
	"crypto/rand"
	"crypto/tls"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"os"
	"os/signal"
	"path/filepath"
	"syscall"
	"time"

	"clusterpilot/web/mesh"
)

const origin = "https://cluster.aglearn.ai"

var client = &http.Client{
	Timeout:       5 * time.Second,
	CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse },
	Transport:     &http.Transport{TLSClientConfig: &tls.Config{MinVersion: tls.VersionTLS12}, IdleConnTimeout: 45 * time.Second, MaxResponseHeaderBytes: 16384, DisableCompression: true},
}

func post(ctx context.Context, path string, src, dst any) bool {
	raw, e := json.Marshal(src)
	if e != nil {
		return false
	}
	req, e := http.NewRequestWithContext(ctx, "POST", origin+path, bytes.NewReader(raw))
	if e != nil {
		return false
	}
	req.Header.Set("Content-Type", "application/json")
	res, e := client.Do(req)
	if e != nil {
		return false
	}
	defer res.Body.Close()
	data, e := io.ReadAll(io.LimitReader(res.Body, 8193))
	return e == nil && res.StatusCode == 200 && mesh.Decode(data, dst) == nil
}
func (i identity) exchange(ctx context.Context, r mesh.PublicationReport) mesh.PublisherReply {
	var v mesh.PublisherReply
	if !post(ctx, mesh.Challenge, struct{}{}, &r.Boot) || len(r.Boot) != 24 ||
		!post(ctx, mesh.PublisherEndpoint, r.Sign(i.signer), &v) {
		return mesh.PublisherReply{}
	}
	return v
}
func report(d decision, state string) mesh.PublicationReport {
	r := mesh.PublicationReport{ID: d.ID, At: time.Now().UnixMilli(), Revision: d.Revision, State: state}
	if state == "running" || state == "disconnected" {
		r.Generation = d.Generation
		r.Digest = d.Hash
	}
	return r
}
func (i identity) serve(ctx context.Context, dir string) bool {
	d, ok := i.load(dir)
	if !ok {
		return false
	}
	r := runner{dir: dir}
	if d.Action != "retired" {
		raw := readItem(networkRole)
		ok := mesh.Decode(raw, &r.role) == nil
		clear(raw)
		if !ok || !r.role.Assignment.Valid(i.id) || r.role.Assignment.Revision > d.Revision || len(r.role.Local) != 32 {
			return false
		}
	} else if !removeItem(networkRole) {
		return false
	}
	defer r.stop()
	marker := filepath.Join(dir, "status.json")
	defer os.Remove(marker)
	ticker := time.NewTicker(time.Second)
	defer ticker.Stop()
	replies := make(chan mesh.PublisherReply, 1)
	busy := false
	var nextSync, nextStart time.Time
	// Never block the offline guard on a network call.
	for {
		if live, ok := i.load(dir); !ok || live != d {
			return false
		}
		if r.cmd != nil && (!r.alive() || !r.guard(d)) {
			r.stop()
			nextStart = time.Now().Add(4 * time.Second)
			nextSync = time.Time{}
		}
		if !busy && !time.Now().Before(nextSync) {
			state := "stopped"
			switch d.Action {
			case "pending":
				state = "pending"
			case "enabled":
				if r.cmd == nil && !time.Now().Before(nextStart) {
					if !r.start(d) {
						nextStart = time.Now().Add(5 * time.Second)
					}
				}
				state = r.health(d)
				if state == "fault" {
					r.stop()
				}
			}
			observation := report(d, state)
			raw, _ := json.Marshal(observation)
			if !atomic(marker, raw) {
				return false
			}
			busy = true
			go func() { replies <- i.exchange(ctx, observation) }()
			nextSync = time.Now().Add(10 * time.Second)
			if state == "fault" || state == "disconnected" {
				nextSync = time.Now().Add(4 * time.Second)
			}
		}
		select {
		case <-ctx.Done():
			return true
		case <-ticker.C:
		case reply := <-replies:
			busy = false
			next, valid := d.next(reply, r.role.Assignment, time.Now())
			if !valid || next == d {
				continue
			}
			r.stop()
			if next.Action == "enabled" && !r.accept(next, reply.Publication) {
				continue
			}
			if !next.save(dir, i.signer) {
				return false
			}
			if next.Action == "retired" {
				if !removeItem(networkRole) {
					return false
				}
				r.role = localRole{}
			}
			d = next
			nextSync = time.Time{}
			nextStart = time.Time{}
		}
	}
}

func execute() bool {
	if len(os.Args) != 2 || os.Geteuid() == 0 {
		return false
	}
	syscall.Umask(0077)
	if os.Args[1] == "self-test" {
		return probeVault()
	}
	home, e := os.UserHomeDir()
	if e != nil {
		return false
	}
	dir := filepath.Join(home, "Library/Application Support/ClusterPilotNode/publisher")
	path, e := os.Executable()
	if e != nil || path != filepath.Join(dir, "clusterpilot-publisher") {
		return false
	}
	actual, e := filepath.EvalSymlinks(dir)
	if e != nil || actual != dir {
		return false
	}
	fi, e := os.Lstat(dir)
	if e != nil || !fi.IsDir() || fi.Mode().Perm() != 0700 || fi.Sys().(*syscall.Stat_t).Uid != uint32(os.Getuid()) {
		return false
	}
	if os.Args[1] == "init" {
		seed := make([]byte, 64)
		rand.Read(seed)
		if !storeItem(registration, seed) {
			return false
		}
		clear(seed)
	}
	seed := readItem(registration)
	i, ok := credentials(seed)
	clear(seed)
	if !ok {
		return false
	}
	switch os.Args[1] {
	case "init", "public":
		fmt.Println(i.code)
		return true
	case "inspect":
		d, ok := i.load(dir)
		var r mesh.PublicationReport
		if !ok || mesh.Decode(small(filepath.Join(dir, "status.json")), &r) != nil ||
			r.ID != d.ID || r.Revision != d.Revision || r.At <= time.Now().Add(-mesh.PublisherFresh).UnixMilli() || r.At > time.Now().Add(time.Second).UnixMilli() {
			return false
		}
		fmt.Printf("publisher %s revision %d state %s generation %d\n", d.Action, d.Revision, r.State, r.Generation)
		return true
	case "import", "serve":
		lock, e := os.OpenFile(filepath.Join(dir, "publisher.lock"), os.O_CREATE|os.O_RDWR|syscall.O_NOFOLLOW, 0600)
		if e != nil {
			return false
		}
		defer lock.Close()
		if syscall.Flock(int(lock.Fd()), syscall.LOCK_EX|syscall.LOCK_NB) != nil {
			return false
		}
		if os.Args[1] == "import" {
			return i.importRole(dir, os.Stdin)
		}
		ctx, cancel := signal.NotifyContext(context.Background(), os.Interrupt, syscall.SIGTERM)
		defer cancel()
		return i.serve(ctx, dir)
	}
	return false
}

func main() {
	if !execute() {
		fmt.Fprintln(os.Stderr, "publisher unavailable, check device registration, signed decision and local service")
		os.Exit(1)
	}
}
