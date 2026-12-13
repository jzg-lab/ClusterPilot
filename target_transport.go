package main

import (
	"errors"
	"io"
	"net/http"
	"sync/atomic"
)

// Each target has its own connection pool. An HTTP/2 request may time out
// before its stream has left the pool, or while another stream is still live.
// CloseIdleConnections alone then leaves the old connection available to the
// next read. Retire the whole pool for future calls, without replaying anything.
type targetTransport struct {
	config *http.Transport
	active atomic.Pointer[http.Transport]
}

func newTargetTransport(config *http.Transport) *targetTransport {
	t := &targetTransport{config: config}
	t.active.Store(config.Clone())
	return t
}

func (t *targetTransport) RoundTrip(r *http.Request) (*http.Response, error) {
	pool := t.active.Load()
	res, err := pool.RoundTrip(r)
	if err != nil {
		t.retire(pool)
		return nil, err
	}
	res.Body = &targetBody{ReadCloser: res.Body, owner: t, pool: pool}
	return res, nil
}

func (t *targetTransport) retire(pool *http.Transport) {
	// A later failure from the same connection cannot discard a healthy replacement.
	if t.active.Load() == pool {
		t.active.CompareAndSwap(pool, t.config.Clone())
	}
	pool.CloseIdleConnections()
}

func (t *targetTransport) CloseIdleConnections() {
	t.active.Load().CloseIdleConnections()
}

type targetBody struct {
	io.ReadCloser
	owner *targetTransport
	pool  *http.Transport
}

func (b *targetBody) Read(p []byte) (int, error) {
	n, err := b.ReadCloser.Read(p)
	if err != nil && !errors.Is(err, io.EOF) {
		b.owner.retire(b.pool)
	}
	return n, err
}

func (b *targetBody) Close() error {
	err := b.ReadCloser.Close()
	if b.owner.active.Load() != b.pool {
		// This call was still running when a sibling retired the pool.
		b.pool.CloseIdleConnections()
	}
	return err
}
