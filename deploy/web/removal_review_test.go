package main

import (
	"clusterpilot/web/mesh"
	"encoding/json"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

func TestReviewSameOwnerAndEvidence(t *testing.T) {
	h := makeNet(t)
	n := h.g.network
	n.exitDir = t.TempDir()
	path := filepath.Join(n.exitDir, "catalog.json")
	v := mesh.Catalog{Generation: 2, Domains: map[string]string{"A": "hub", "B": "b", "C": "c", "Mac": "other"}, Items: []mesh.Resource{{Kind: "project", ID: "ClusterPilot", Owner: "Mac", Allowed: []string{}}}}
	save := func() {
		if !v.Valid() || os.WriteFile(path, []byte(marshal(v)), 0600) != nil {
			t.Fatal("bad test catalog")
		}
	}
	save()
	var out removal
	first := h.call(t, previewPath, `{"revision":1,"node":"Mac"}`, h.login, origin, 200)
	if json.Unmarshal([]byte(first), &out) != nil || out.Rechecked || out.CanRemove || len(out.ReviewID) != 24 ||
		out.Next != "verify_project_copy" || len(out.Resources) != 1 || out.Resources[0].Reason != "project_copy_unverified" {
		t.Fatalf("incomplete project impact: %s", first)
	}
	cmd := marshal(map[string]any{"revision": 1, "node": "Mac", "reviewId": out.ReviewID})
	h.call(t, reviewPath, cmd, "", origin, 401)
	h.call(t, reviewPath, cmd, h.login, "", 403)
	h.call(t, reviewPath, strings.Replace(cmd, "Mac", "D", 1), h.login, origin, 409)
	h.call(t, reviewPath, cmd[:len(cmd)-1]+`,"force":true}`, h.login, origin, 400)
	h.call(t, reviewPath, cmd[:len(cmd)-1]+`,"node":"Mac"}`, h.login, origin, 400)
	h.call(t, reviewPath, `{"revision":1,"node":"Mac","reviewId":null}`, h.login, origin, 400)
	var fresh removal
	raw := h.call(t, reviewPath, cmd, h.login, origin, 200)
	if json.Unmarshal([]byte(raw), &fresh) != nil || fresh.CanRemove || !fresh.Rechecked ||
		fresh.Evidence != out.Evidence || fresh.ValidUntil != out.ValidUntil || fresh.ReviewID != out.ReviewID {
		t.Fatal("invalidated the original limit")
	}
	v.Generation++
	save()
	h.call(t, reviewPath, cmd, h.login, origin, 409)
	if n.current().Policy.Revision != 1 || n.nextReview != 1 {
		t.Fatal("recheck changed state")
	}
}

func TestReviewExpiryAndCapacityChange(t *testing.T) {
	now := time.Now()
	n := makeNet(t).g.network
	fake := removal{Node: "C", Revision: 1, ValidUntil: now.Add(time.Second).UnixMilli(), Evidence: "old"}
	v, code := n.review(fake, "first", "", now)
	if code != 200 {
		t.Fatal("preview refused")
	}
	current := fake
	current.ValidUntil = now.Add(time.Minute).UnixMilli()
	blocked := func(owner string, at time.Time) {
		if _, code := n.review(current, owner, v.ReviewID, at); code != 409 {
			t.Fatal("stale or foreign review accepted")
		}
	}
	blocked("second", now)
	blocked("first", now.Add(time.Second))
	blocked("first", now.Add(-time.Second))
	current.Evidence = "slot now taken"
	blocked("first", now)
	current.Evidence = fake.Evidence
	for i := 0; i < len(n.reviews); i++ {
		n.review(fake, "first", "", now)
	}
	blocked("first", now)
}

func TestPublishedProjectCatalog(t *testing.T) {
	var catalog mesh.Catalog
	data, err := os.ReadFile("../peer/exit-catalog.json")
	if err != nil || mesh.Decode(data, &catalog) != nil || !catalog.Valid() || catalog.Generation != 2 {
		t.Fatal("invalid production catalog")
	}
	for _, node := range []string{"Mac", "B", "C"} {
		got := catalog.Simulate(node, nil)
		count := 0
		for _, it := range got {
			if it.Reason == "project_copy_unverified" && it.ID == "ClusterPilot" {
				count++
			}
		}
		if (node == "Mac") != (count == 1) || len(got) != count+2 {
			t.Fatalf("%s unexpected named actions or projects", node)
		}
	}
}
