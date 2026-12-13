package main

import (
	"context"
	"errors"
	"io"
	"net"
	"net/http"
	"net/http/httptest"
	"strings"
	"sync/atomic"
	"testing"
	"time"
)

// An HTTP/2 stream timing out does not necessarily retire the underlying
// connection. Test that resetting the idle pool neither duplicates a read
// nor cancels an unrelated active stream on that connection.
func TestReadTransportRecovery(t *testing.T) {
	var requests atomic.Int32
	var first, fresh atomic.Value
	keep := make(chan struct{})
	done := make(chan struct{})
	release := make(chan struct{})
	ctx, cancel := context.WithTimeout(context.Background(), 8*time.Second)
	origin := strings.Repeat("a", 32)
	slow := strings.Repeat("b", 32)
	next := strings.Repeat("c", 32)
	srv := httptest.NewUnstartedServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		requests.Add(1)
		if r.ProtoMajor != 2 {
			t.Error("HTTP/2 required")
		}
		id := r.Header.Get(requestIDHeader)
		switch id {
		case origin:
			first.Store(r.RemoteAddr)
			close(keep)
			select {
			case <-release:
			case <-r.Context().Done():
				t.Error("active stream lost")
				return
			}
		case next:
			fresh.Store(r.RemoteAddr)
		case slow:
			if r.RemoteAddr != first.Load() {
				t.Error("expected an old shared HTTP/2 connection")
			}
			<-r.Context().Done()
			close(done)
			return
		}
		respond(w, http.StatusOK, sample{id, "ok", time.Now().UTC()})
	}))
	srv.EnableHTTP2 = true
	srv.StartTLS()
	defer srv.Close()
	defer cancel()
	u := upstream{url: srv.URL + "/v1/hostname", token: strings.Repeat("9", 64), client: &http.Client{Transport: newTargetTransport(srv.Client().Transport.(*http.Transport))}}
	query := func(ctx context.Context, id string) event {
		e := event{Action: "hostname", RequestID: id}
		u.query(httptest.NewRequest(http.MethodGet, "/", nil).WithContext(ctx), &e)
		return e
	}
	other := make(chan event, 1)
	go func() { other <- query(ctx, origin) }()
	select {
	case <-keep:
	case <-ctx.Done():
		t.Fatal("control request not received")
	}
	short, stop := context.WithTimeout(ctx, 250*time.Millisecond)
	defer stop()
	timeout := query(short, slow)
	// A live sibling keeps the old connection non-idle until after the new call.
	recovered := query(ctx, next)
	close(release)
	if timeout.Result != "unreachable" || timeout.FailurePhase != "transport_timeout" {
		t.Fatalf("timeout: %+v", timeout)
	}
	select {
	case <-done:
	case <-ctx.Done():
		t.Fatal("timed-out stream remained open")
	}
	if e := <-other; e.Result != "ok" || e.RequestID != origin {
		t.Fatalf("control read: %+v", e)
	}
	if recovered.Result != "ok" || recovered.RequestID != next || fresh.Load() == first.Load() {
		t.Fatalf("expected new connection for next read: %+v", recovered)
	}
	if n := requests.Load(); n != 3 {
		t.Fatalf("made %d attempts for three requests", n)
	}
}

// Releasing idle connections on one target must not break another target's
// connection or a stream that is already carrying a request.
func TestDiscardIdleBeforeRead(t *testing.T) {
	started, release := make(chan struct{}), make(chan struct{})
	addrs := make(chan string, 8)
	srv := httptest.NewTLSServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		id := r.Header.Get(requestIDHeader)
		addrs <- r.RemoteAddr
		if id == strings.Repeat("c", 32) {
			close(started)
			select {
			case <-release:
			case <-r.Context().Done():
				t.Error("active request was canceled")
				return
			}
		}
		respond(w, http.StatusOK, sample{id, "ok", time.Now().UTC()})
	}))
	defer srv.Close()
	defer func() {
		select {
		case <-release:
		default:
			close(release)
		}
	}()
	newTarget := func(discard bool) upstream {
		return upstream{url: srv.URL + "/v1/hostname", token: strings.Repeat("9", 64),
			discardIdleBeforeRead: discard, client: &http.Client{Timeout: 5 * time.Second,
				Transport: newTargetTransport(srv.Client().Transport.(*http.Transport))}}
	}
	normal, mobile := newTarget(false), newTarget(true)
	read := func(target upstream, id string) {
		e := event{Action: "hostname", RequestID: strings.Repeat(id, 32)}
		target.query(httptest.NewRequest(http.MethodGet, "/", nil), &e)
		if e.Result != "ok" {
			t.Errorf("read %s: %s", id, e.Result)
		}
	}
	address := func() string {
		t.Helper()
		select {
		case addr := <-addrs:
			return addr
		case <-time.After(5 * time.Second):
			t.Fatal("no connection observed")
			return ""
		}
	}
	read(normal, "a")
	read(mobile, "b")
	oldNormal, oldMobile := address(), address()
	finished := make(chan struct{})
	go func() { defer close(finished); read(mobile, "c") }()
	select {
	case <-started:
	case <-time.After(5 * time.Second):
		t.Fatal("missing active read")
	}
	active := address()
	read(mobile, "d")
	concurrent := address()
	close(release)
	<-finished
	read(normal, "e")
	if address() != oldNormal || active == oldMobile || concurrent == active || len(addrs) != 0 {
		t.Fatal("wrong connection reuse or replay")
	}
}

func TestRetireIdleAfterTransportTimeout(t *testing.T) {
	var attempts atomic.Int32
	tr := newTargetTransport(&http.Transport{DialContext: func(ctx context.Context, network, address string) (net.Conn, error) {
		attempts.Add(1)
		return nil, context.DeadlineExceeded
	}})
	node := upstream{url: "https://example.invalid/v1/hostname", client: &http.Client{Transport: tr}}
	old := tr.active.Load()
	e := event{RequestID: strings.Repeat("b", 32), Action: "hostname"}
	node.query(httptest.NewRequest(http.MethodGet, "/", nil), &e)
	current := tr.active.Load()
	if current == old || e.FailurePhase != "transport_timeout" {
		t.Fatal("did not retire connection pool after read timeout")
	}
	if _, status := node.sendConfirmation(context.Background(), e.RequestID, signedWindow{}); status != "unreachable" || current == tr.active.Load() {
		t.Fatal("did not retire connection pool after confirmation timeout")
	}
	if attempts.Load() != 2 {
		t.Fatalf("unexpected number of dials: %d", attempts.Load())
	}
}

func TestLateFailureAndIncompleteResponse(t *testing.T) {
	tr := newTargetTransport(http.DefaultTransport.(*http.Transport))
	unrelated := newTargetTransport(http.DefaultTransport.(*http.Transport))
	ok := unrelated.active.Load()
	old := tr.active.Load()
	failed := &targetBody{ReadCloser: io.NopCloser(io.LimitReader(strings.NewReader(""), 1)), owner: tr, pool: old}
	if _, err := failed.Read(make([]byte, 1)); !errors.Is(err, io.EOF) || tr.active.Load() != old {
		t.Fatal("ordinary EOF discarded a healthy pool")
	}
	rd, wr := io.Pipe()
	_ = wr.CloseWithError(io.ErrUnexpectedEOF)
	failed.ReadCloser = rd
	if _, err := failed.Read(make([]byte, 1)); !errors.Is(err, io.ErrUnexpectedEOF) {
		t.Fatal(err)
	}
	current := tr.active.Load()
	if current == old {
		t.Fatal("truncated response left the old pool available")
	}
	_ = failed.Close()
	tr.retire(old)
	if tr.active.Load() != current || unrelated.active.Load() != ok {
		t.Fatal("late failure discarded a healthy pool")
	}
}
