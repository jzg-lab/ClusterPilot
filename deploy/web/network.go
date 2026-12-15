package main

import (
	"bytes"
	"crypto/ed25519"
	"encoding/json"
	"errors"
	"io"
	"net/http"
	"net/netip"
	"os"
	"sync"
	"time"

	"clusterpilot/web/mesh"
)

const (
	statusPath  = "/api/network/status"
	editPath    = "/api/network/failover"
	previewPath = "/api/network/removal-preview"
	reviewPath  = "/api/network/removal-review"
)

type change struct {
	Policy    mesh.Policy `json:"policy"`
	ChangedAt int64       `json:"changedAtMs"`
	Actor     string      `json:"browserId"`
}
type network struct {
	mu            sync.Mutex
	topology      mesh.Topology
	keys          map[string]ed25519.PublicKey
	boot          string
	file          string
	history       []change
	observations  map[string]mesh.Report
	evidenceFile  string
	admissionFile string
	readFile      string
	publisher     *publisherControl
	exitDir       string
	reviews       [64]exitReview
	nextReview    int
	egress        map[string]hash
}

func loadNetwork(registry, path string) (*network, error) {
	return loadNetworkFor(mesh.Pilot(), registry, path)
}

func loadNetworkFor(t mesh.Topology, registry, path string) (*network, error) {
	n := &network{topology: t, file: path, boot: randomID(18), observations: make(map[string]mesh.Report), egress: make(map[string]hash)}
	invalid := errors.New("check contact registration and saved policy")
	read := func(path string, private bool, dst any) error {
		fi, err := os.Lstat(path)
		if err != nil || !fi.Mode().IsRegular() || fi.Size() > 8192 || fi.Mode().Perm()&0022 != 0 || (private && fi.Mode().Perm()&0077 != 0) {
			return invalid
		}
		data, err := os.ReadFile(path)
		if err != nil || mesh.Decode(data, dst) != nil {
			return invalid
		}
		return nil
	}
	if read(registry, false, &n.keys) != nil || len(n.keys) == 0 || len(n.keys) > len(t.Members()) {
		return nil, invalid
	}
	used := map[string]bool{}
	for id, key := range n.keys {
		if !t.Member(id) || len(key) != 32 || used[string(key)] || bytes.Equal(key, make([]byte, 32)) {
			return nil, invalid
		}
		used[string(key)] = true
	}
	// Never initialize over a missing, rolled-back or damaged deployment.
	if read(path, true, &n.history) != nil || len(n.history) < 1 || len(n.history) > 32 {
		return nil, invalid
	}
	for i, c := range n.history {
		if !t.Allows(c.Policy) || (c.Policy.Revision == 1 && (c.Policy != t.Initial() || c.Actor != "setup")) ||
			(c.Policy.Revision > 1 && len(c.Actor) != 22) || c.ChangedAt <= 0 {
			return nil, invalid
		}
		if i > 0 {
			last := n.history[i-1]
			if c.Policy.Revision != last.Policy.Revision+1 || c.Policy.Primary == last.Policy.Primary || c.ChangedAt < last.ChangedAt {
				return nil, invalid
			}
		}
	}
	return n, nil
}

func (n *network) current() change { return n.history[len(n.history)-1] }

func (n *network) receive(p mesh.Packet, now time.Time) (mesh.Policy, bool) {
	return n.receiveFrom(p, now, "")
}

func (n *network) receiveFrom(p mesh.Packet, now time.Time, remote string) (mesh.Policy, bool) {
	r := p.Report
	if !n.topology.Verify(p, n.boot, n.keys[r.Node], now) {
		return mesh.Policy{}, false
	}
	n.mu.Lock()
	defer n.mu.Unlock()
	if r.At <= n.observations[r.Node].At {
		return mesh.Policy{}, false
	}
	// The separate admission service independently verifies B's signature,
	// time and approved digest. It never trusts a decision made by the web.
	if n.topology.IsPilot() && r.Admission != "" && n.evidenceFile != "" {
		raw, _ := json.Marshal(p)
		if writePrivate(n.evidenceFile, raw) != nil {
			return mesh.Policy{}, false
		}
	}
	n.observations[r.Node] = r
	delete(n.egress, r.Node)
	if addr, err := netip.ParseAddrPort(remote); err == nil && addr.Addr().IsGlobalUnicast() {
		n.egress[r.Node] = digest(n.boot + "\x00" + addr.Addr().Unmap().String())
	}
	return n.current().Policy, true
}

// Machines receive just the current order over authenticated HTTPS. Their
// signatures cannot change it or authorize any browser or peer request.
func (g *gateway) exchangeLinks(w http.ResponseWriter, r *http.Request) {
	compare := r.URL.Path == mesh.RosterChallenge || r.URL.Path == mesh.RosterEndpoint
	if (compare && g.roster == nil) || (!compare && g.network == nil) || r.Method != "POST" || r.URL.RawQuery != "" || r.URL.ForceQuery ||
		r.Header.Get("Content-Type") != "application/json" || len(r.Header.Values("Content-Type")) != 1 ||
		len(r.Header.Values("Origin"))+len(r.Header.Values("Cookie"))+len(r.Header.Values("Authorization"))+len(r.Header.Values("Content-Encoding")) != 0 {
		http.NotFound(w, r)
		return
	}
	raw, err := io.ReadAll(http.MaxBytesReader(w, r.Body, 4096))
	if err == nil {
		if r.URL.Path == mesh.RosterChallenge && string(raw) == "{}" {
			respondJSON(w, g.roster.boot)
			return
		}
		if r.URL.Path == mesh.Challenge && string(raw) == "{}" {
			respondJSON(w, g.network.boot)
			return
		}
		var receipt mesh.RosterPacket
		if r.URL.Path == mesh.RosterEndpoint && mesh.Decode(raw, &receipt) == nil {
			if current, ok := g.roster.exchange(receipt, time.Now()); ok {
				respondJSON(w, current)
				return
			}
		}
		var publication mesh.PublisherPacket
		if r.URL.Path == mesh.PublisherEndpoint && mesh.Decode(raw, &publication) == nil {
			if decision, ok := g.network.publisherExchange(publication, time.Now()); ok {
				respondJSON(w, decision)
				return
			}
		}
		var packet mesh.Packet
		if r.URL.Path == mesh.Endpoint && mesh.Decode(raw, &packet) == nil {
			if order, ok := g.network.receiveFrom(packet, time.Now(), r.RemoteAddr); ok {
				respondJSON(w, order)
				return
			}
		}
	}
	reply(w, 403, "设备回报未被接受。")
}

type nodeStatus struct {
	Node      string            `json:"node"`
	State     string            `json:"state"`
	Observed  int64             `json:"observedAtMs,omitempty"`
	Revision  uint64            `json:"appliedRevision,omitempty"`
	Links     map[string]string `json:"links,omitempty"`
	Preferred string            `json:"availableContact,omitempty"`
}

type route struct {
	From string `json:"from"`
	To   string `json:"to"`
	Via  string `json:"via"`
}

type snapshot struct {
	topology         mesh.Topology
	Policy           mesh.Policy    `json:"policy"`
	DirectFirst      bool           `json:"directFirst"`
	Contacts         []string       `json:"contacts"`
	At               int64          `json:"asOfMs"`
	ChangedAt        int64          `json:"changedAtMs"`
	Nodes            []nodeStatus   `json:"nodes"`
	Paths            []route        `json:"paths"`
	PublisherDevices *publisherList `json:"publisherDevices,omitempty"`
	Publishers       []string       `json:"admissionPublishers"`
	StandbyAdmission *admissionView `json:"standbyAdmission,omitempty"`
	ReadDelivery     *deliveryView  `json:"readDelivery,omitempty"`
	SharedEgress     []sharedEgress `json:"sharedEgress"`
}

func fresh(r mesh.Report, now time.Time) bool {
	return r.At > now.Add(-mesh.Fresh).UnixMilli() && r.At <= now.Add(5*time.Second).UnixMilli()
}

func (n *network) view(now time.Time) snapshot {
	c := n.current()
	t := n.topology
	contacts := t.Contacts()
	s := snapshot{topology: t, Policy: c.Policy, DirectFirst: true, Contacts: contacts[:], At: now.UnixMilli(), ChangedAt: c.ChangedAt, Publishers: []string{t.AdmissionSource()}}
	// These receipts have no deployment binding. Only v1 may consume them.
	if t.IsPilot() {
		s.StandbyAdmission = readAdmission(n.admissionFile, now)
		s.PublisherDevices = n.publisher.view(now, s.StandbyAdmission)
		s.ReadDelivery = delivery(n.readFile, now)
	}
	s.SharedEgress = []sharedEgress{}
	if s.StandbyAdmission != nil && s.StandbyAdmission.State == "running" {
		s.Publishers = append(s.Publishers, t.Controller())
	}
	if s.PublisherDevices != nil {
		for _, d := range s.PublisherDevices.Devices {
			if d.State == "running" {
				s.Publishers = append(s.Publishers, d.ID)
			}
		}
	}
	members := t.Members()
	for i, id := range members {
		r, ok := n.observations[id]
		x := nodeStatus{Node: id, State: "unknown", Observed: r.At}
		switch {
		case n.keys[id] == nil:
			x.State = "unregistered"
		case !ok:
		case !fresh(r, now):
			x.State = "stale"
		default:
			x.Revision = r.Policy.Revision
			x.Links = r.Links
			switch {
			case r.Policy.Revision < c.Policy.Revision:
				x.State = "pending"
			case r.Policy != c.Policy:
				x.State = "conflict"
			default:
				x.State = "applied"
				for _, candidate := range []string{r.Policy.Primary, r.Policy.Standby} {
					if id == candidate {
						continue
					}
					link := r.Links[candidate]
					if link == "up" && x.Preferred == "" {
						x.Preferred = candidate
					}
					if link != "up" {
						x.State = "degraded"
					}
				}
			}
		}
		s.Nodes = append(s.Nodes, x)
		for _, peer := range members[i+1:] {
			other := n.observations[peer]
			if n.egress[id] != (hash{}) && n.egress[id] == n.egress[peer] && fresh(r, now) && fresh(other, now) {
				s.SharedEgress = append(s.SharedEgress, sharedEgress{id, peer})
			}
			via := "unknown"
			// A change of order does not imply a new path. Wait until both
			// peers have actually observed it under the current policy.
			delta := r.At - other.At
			if r.Policy == c.Policy && other.Policy == c.Policy && fresh(r, now) && fresh(other, now) &&
				delta >= -30000 && delta <= 30000 && r.Paths[peer] != "" && r.Paths[peer] == other.Paths[id] {
				via = r.Paths[peer]
			}
			s.Paths = append(s.Paths, route{id, peer, via})
		}
	}
	return s
}

// Saved decisions are compare-and-swap. A replay of the immediately preceding
// change returns the same receipt. A superseded request cannot roll back.
func (n *network) update(p mesh.Policy, actor string, now time.Time) int {
	c := n.current()
	if !n.topology.Allows(p) {
		return 400
	}
	if p.Revision+1 == c.Policy.Revision && p.Primary == c.Policy.Primary {
		return 200
	}
	if p.Revision != c.Policy.Revision || c.ChangedAt > now.UnixMilli() {
		return 409
	}
	if p == c.Policy {
		return 200
	}
	witnesses := 0
	for _, r := range n.observations {
		if !fresh(r, now) {
			continue
		}
		if !n.topology.Allows(r.Policy) || r.Policy.Revision > c.Policy.Revision ||
			r.Policy.Revision == c.Policy.Revision && r.Policy != c.Policy {
			return 409
		}
		if r.Links[p.Primary] == "up" {
			witnesses++
		}
	}
	// Do not require the failed contact or an offline laptop to approve failover.
	if witnesses < 2 || p.Revision >= mesh.MaxRevision {
		return 409
	}
	p.Revision++
	history := append(n.history[:len(n.history):len(n.history)], change{p, now.UnixMilli(), actor})
	if len(history) > 32 {
		history = history[1:]
	}
	data, err := json.Marshal(history)
	if err != nil || writePrivate(n.file, data) != nil {
		return 503
	}
	n.history = history
	return 200
}

type netInput struct {
	revision                     uint64
	reviewID                     string
	digest                       string
	primary, standby, node       string
	code, name, host, id, action string
}

func readNetInput(raw []byte, path string) (netInput, bool) {
	var x netInput
	// Decoder.DisallowUnknownFields alone still accepts duplicate keys and
	// case-insensitive aliases. Parse flat commands by exact key.
	d := json.NewDecoder(bytes.NewReader(raw))
	t, err := d.Token()
	if err != nil || t != json.Delim('{') {
		return x, false
	}
	fields := map[string]any{}
	switch path {
	case statusPath, publishersPath, rosterStatusPath:
	case rosterApprovePath:
		fields = map[string]any{"revision": &x.revision, "digest": &x.digest}
	case enrollPublisherPath:
		fields = map[string]any{"revision": &x.revision, "name": &x.name, "host": &x.host, "code": &x.code}
	case decidePublisherPath:
		fields = map[string]any{"revision": &x.revision, "id": &x.id, "action": &x.action}
	case editPath:
		fields = map[string]any{"revision": &x.revision, "primary": &x.primary, "standby": &x.standby}
	case previewPath:
		fields = map[string]any{"revision": &x.revision, "node": &x.node}
	case reviewPath:
		fields = map[string]any{"revision": &x.revision, "node": &x.node, "reviewId": &x.reviewID}
	default:
		return x, false
	}
	for d.More() {
		k, err := d.Token()
		name, ok := k.(string)
		if err != nil || !ok || fields[name] == nil || d.Decode(fields[name]) != nil {
			return x, false
		}
		delete(fields, name)
	}
	t, err = d.Token()
	if t != json.Delim('}') || err != nil || len(fields) > 0 {
		return x, false
	}
	_, err = d.Token()
	return x, err == io.EOF && (path == statusPath || path == publishersPath || path == rosterStatusPath || x.revision > 0 && x.revision <= mesh.MaxRevision)
}

func (g *gateway) serveNetwork(w http.ResponseWriter, r *http.Request, login string) {
	if !g.sessions.valid(login, time.Now()) {
		authError(w, errDenied, "请先登录。")
		return
	}
	if g.network == nil && !rosterPath(r.URL.Path) {
		reply(w, 503, "网络设置尚未就绪。")
		return
	}
	raw, err := io.ReadAll(http.MaxBytesReader(w, r.Body, 1024))
	x, ok := readNetInput(raw, r.URL.Path)
	if err != nil || !ok || r.URL.ForceQuery || len(r.Header.Values("Content-Type")) != 1 {
		reply(w, 400, "请检查请求字段。")
		return
	}
	data, status := g.networkAction(x, login, r.URL.Path)
	if rosterPath(r.URL.Path) {
		switch status {
		case 409:
			reply(w, status, "候选设备或名册版本已变化，请重新核对。")
			return
		case 503:
			reply(w, status, "对照名册不可用，请核对本机状态。")
			return
		}
	}
	if status == 409 && (r.URL.Path == reviewPath || r.URL.Path == previewPath) {
		reply(w, status, "退网预演已变化或过期，请重新核对影响。")
		return
	}
	if publisherPath(r.URL.Path) {
		switch status {
		case 409:
			reply(w, status, "请刷新发布设备名册，核对设备身份、名称和当前状态。")
			return
		case 503:
			reply(w, status, "发布设备名册暂时不可用。")
			return
		case 400:
			reply(w, status, "请核对设备登记码、名称和操作。")
			return
		}
	}
	switch status {
	case 200:
		respondJSON(w, data)
	case 401:
		authError(w, errDenied, "请先登录。")
	case 403:
		authError(w, errVerify, "")
	case 409:
		reply(w, status, "请刷新策略，确认有两个节点近期连通所选入口。")
	case 503:
		reply(w, status, "无法保存主备顺序，请重新核实。")
	default:
		reply(w, status, "请检查设备和主备选择。")
	}
}

func (g *gateway) networkAction(x netInput, login, path string) (any, int) {
	n := g.network
	var lock *sync.Mutex
	if rosterPath(path) {
		if g.roster == nil {
			return nil, 503
		}
		lock = &g.roster.mu
	} else {
		lock = &n.mu
	}
	lock.Lock()
	defer lock.Unlock()
	// Recheck after reading the bounded body, and serialize a write with logout.
	g.sessions.mu.Lock()
	defer g.sessions.mu.Unlock()
	now := time.Now()
	user, ok := g.sessions.lookup(login, now)
	if !ok {
		return nil, 401
	}
	switch path {
	case rosterStatusPath, rosterApprovePath:
		if path == rosterApprovePath {
			if !now.Before(user.verifiedUntil) {
				return nil, 403
			}
			if status := g.roster.approve(x, user.ID, now); status != 200 {
				return nil, status
			}
		}
		return g.roster.view(), 200
	case publishersPath, enrollPublisherPath, decidePublisherPath:
		if n.publisher == nil {
			return nil, 503
		}
		if path != publishersPath {
			if !now.Before(user.verifiedUntil) {
				return nil, 403
			}
			if status := n.publisher.change(x, path, user.ID, now); status != 200 {
				return nil, status
			}
		}
		return n.publisher.view(now, readAdmission(n.admissionFile, now)), 200
	case editPath:
		if !now.Before(user.verifiedUntil) {
			return nil, 403
		}
		if code := n.update(mesh.Policy{Revision: x.revision, Primary: x.primary, Standby: x.standby}, user.ID, now); code != 200 {
			return nil, code
		}
	case previewPath, reviewPath:
		if path == reviewPath && len(x.reviewID) != 24 {
			return nil, 400
		}
		if x.revision != n.current().Policy.Revision {
			return nil, 409
		}
		if x.node == n.topology.Controller() || !n.topology.Member(x.node) && !n.topology.RelayOnly(x.node) {
			return nil, 400
		}
		s := n.view(now)
		return n.review(n.assess(s, x.node, now), user.ID, x.reviewID, now)
	case statusPath:
	default:
		return nil, 400
	}
	return n.view(now), 200
}
