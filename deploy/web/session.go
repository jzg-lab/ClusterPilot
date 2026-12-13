package main

import (
	"crypto/sha256"
	"encoding/base32"
	"errors"
	"slices"
	"strings"
	"sync"
	"time"
	"unicode"
	"unicode/utf8"
)

const (
	codeLifetime     = 5 * time.Minute
	transferLifetime = 60 * time.Second
	loginLifetime    = 12 * time.Hour
	trustLifetime    = 30 * 24 * time.Hour
	verifyLifetime   = 5 * time.Minute
	sessionName      = "__Host-clusterpilot"
)

type hash = [sha256.Size]byte

func digest(s string) hash { return sha256.Sum256([]byte(s)) }

var (
	errLimited = errors.New("too many attempts")
	errDenied  = errors.New("not authorized")
	errVerify  = errors.New("recent verification required")
	errFull    = errors.New("too many passkeys")
	errName    = errors.New("invalid display name")
	errGone    = errors.New("entry no longer exists")
)

type grant struct {
	sum   hash
	until time.Time
}

type sessions struct {
	mu                 sync.Mutex
	path               string
	state              ownerState
	recovery, transfer grant
	attempts           map[string]int
	window             time.Time
	total              int
	pending            map[hash]ceremony
}

func newSessions() *sessions {
	return &sessions{
		state:   ownerState{Version: stateVersion, Handle: randomBytes(32)},
		pending: make(map[hash]ceremony),
	}
}

// Only the private control socket can mint either type of one-use grant.
// Opening the Mac launcher doesn't invalidate a recovery code for another device.
func (s *sessions) issue(now time.Time) string {
	s.mu.Lock()
	defer s.mu.Unlock()
	raw := base32.StdEncoding.EncodeToString(randomBytes(8))[:12]
	s.recovery = grant{digest(raw), now.Add(codeLifetime)}
	return raw[:4] + "-" + raw[4:8] + "-" + raw[8:]
}
func (s *sessions) handoff(now time.Time) string {
	s.mu.Lock()
	defer s.mu.Unlock()
	raw := randomID(32)
	s.transfer = grant{digest(raw), now.Add(transferLifetime)}
	return raw
}

type signIn struct {
	previous, name string
	remember       bool
}

func (s *sessions) exchange(raw, source string, mac bool, opts signIn, now time.Time) (string, error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	if !now.Before(s.window) {
		s.window = now.Add(time.Minute)
		s.attempts = make(map[string]int)
		s.total = 0
	}
	if s.total >= 180 || s.attempts[source] >= 8 {
		return "", errLimited
	}
	s.total++
	s.attempts[source]++
	g := &s.recovery
	if mac {
		g = &s.transfer
	} else {
		raw = strings.ToUpper(strings.NewReplacer("-", "", " ", "").Replace(strings.TrimSpace(raw)))
	}
	if !now.Before(g.until) || digest(raw) != g.sum {
		return "", errDenied
	}
	*g = grant{}
	delete(s.attempts, source)
	return s.start(s.state.active(now), opts, "", now)
}

// Caller holds s.mu. Rotate the old session and commit any passkey updates
// together with the new login. Temporary logins can't evict trusted ones.
func (s *sessions) start(next ownerState, opts signIn, key string, now time.Time) (string, error) {
	token := randomID(32)
	previous := digest(opts.previous)
	label := entry{ID: randomID(16), Name: opts.name, Created: now}
	if b, found := s.lookup(opts.previous, now); found {
		label.ID = b.ID
		label.Alias = b.Alias
	}
	next.Browsers = slices.DeleteFunc(next.Browsers, func(b browser) bool { return b.Digest == previous })
	n := 0
	for _, b := range next.Browsers {
		if b.Remember == opts.remember {
			n++
		}
	}
	if n >= maxBrowsers {
		i := slices.IndexFunc(next.Browsers, func(b browser) bool { return b.Remember == opts.remember })
		next.Browsers = slices.Delete(next.Browsers, i, i+1)
	}
	ttl := loginLifetime
	if opts.remember {
		ttl = trustLifetime
	}
	next.Browsers = append(next.Browsers, browser{
		entry: label, Key: key, Remember: opts.remember,
		Until: now.Add(ttl), verifiedUntil: now.Add(verifyLifetime), Digest: digest(token),
	})
	if err := s.commit(next); err != nil {
		return "", err
	}
	return token, nil
}

func (s *sessions) lookup(login string, now time.Time) (browser, bool) {
	if login != "" {
		sum := digest(login)
		for _, b := range s.state.Browsers {
			if b.Digest == sum && !now.Before(b.Created) && now.Before(b.Until) {
				return b, true
			}
		}
	}
	return browser{}, false
}

func (s *sessions) valid(login string, now time.Time) bool {
	s.mu.Lock()
	defer s.mu.Unlock()
	_, ok := s.lookup(login, now)
	return ok
}

func (s *sessions) revoke(login string) error {
	s.mu.Lock()
	defer s.mu.Unlock()
	sum := digest(login)
	next := s.state
	i := slices.IndexFunc(next.Browsers, func(b browser) bool { return b.Digest == sum })
	if i < 0 {
		return nil
	}
	next.Browsers = slices.Delete(slices.Clone(next.Browsers), i, i+1)
	return s.commit(next)
}

func (s *sessions) revokeAll() error {
	s.mu.Lock()
	defer s.mu.Unlock()
	clear(s.pending)
	s.recovery = grant{}
	s.transfer = grant{}
	next := s.state
	next.Browsers = nil
	return s.commit(next)
}

type browserInfo struct {
	entry
	Until    time.Time `json:"until"`
	Remember bool      `json:"remember"`
	Current  bool      `json:"current"`
}
type accessInfo struct {
	Fresh      bool          `json:"fresh"`
	Browsers   []browserInfo `json:"browsers"`
	Keys       []entry       `json:"keys"`
	CurrentKey string        `json:"currentKey,omitempty"`
}

func (s *sessions) access(login string, now time.Time) (accessInfo, bool) {
	s.mu.Lock()
	defer s.mu.Unlock()
	current, ok := s.lookup(login, now)
	if !ok {
		return accessInfo{}, false
	}
	info := accessInfo{Fresh: now.Before(current.verifiedUntil), Keys: []entry{}, CurrentKey: current.Key}
	for _, k := range s.state.Keys {
		info.Keys = append(info.Keys, k.entry)
	}
	for _, b := range s.state.Browsers {
		if now.Before(b.Until) {
			info.Browsers = append(info.Browsers, browserInfo{b.entry, b.Until, b.Remember, b.ID == current.ID})
		}
	}
	return info, true
}

func (s *sessions) remove(login, kind, id string, now time.Time) (bool, error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	current, ok := s.lookup(login, now)
	if !ok {
		return false, errDenied
	}
	if !now.Before(current.verifiedUntil) {
		return false, errVerify
	}
	next := s.state.active(now)
	var signedOut bool
	switch kind {
	case "browser":
		if id == "" {
			return false, errDenied
		}
		next.Browsers = slices.DeleteFunc(next.Browsers, func(b browser) bool { return b.ID == id })
		signedOut = current.ID == id
	case "others":
		next.Browsers = slices.DeleteFunc(next.Browsers, func(b browser) bool { return b.ID != current.ID })
	case "key":
		if id == "" {
			return false, errDenied
		}
		next.Keys = slices.DeleteFunc(next.Keys, func(k passkey) bool { return k.ID == id })
		next.Browsers = slices.DeleteFunc(next.Browsers, func(b browser) bool { return b.Key == id })
		signedOut = current.Key == id
	default:
		return false, errDenied
	}
	return signedOut, s.commit(next)
}

// Opt-in after a temporary sign-in is allowed only with recent proof of ownership.
func (s *sessions) trust(login string, now time.Time) (string, error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	current, ok := s.lookup(login, now)
	if !ok {
		return "", errDenied
	}
	if !now.Before(current.verifiedUntil) {
		return "", errVerify
	}
	if current.Remember {
		return "", errDenied
	}
	return s.start(s.state.active(now), signIn{login, current.Name, true}, current.Key, now)
}

func (s *sessions) rename(login, id, alias string, now time.Time) error {
	s.mu.Lock()
	defer s.mu.Unlock()
	b, ok := s.lookup(login, now)
	if !ok {
		return errDenied
	}
	if !now.Before(b.verifiedUntil) {
		return errVerify
	}
	alias = strings.TrimSpace(alias)
	if utf8.RuneCountInString(alias) > 24 || strings.IndexFunc(alias, func(r rune) bool { return !unicode.IsPrint(r) }) != -1 {
		return errName
	}
	next := s.state.active(now)
	for i, k := range next.Keys {
		if k.ID == id {
			next.Keys[i].Alias = alias
			return s.commit(next)
		}
	}
	for i, b := range next.Browsers {
		if b.ID == id {
			next.Browsers[i].Alias = alias
			return s.commit(next)
		}
	}
	return errGone
}
