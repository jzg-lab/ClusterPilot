package main

import (
	"bytes"
	"time"

	"github.com/go-webauthn/webauthn/protocol"
	"github.com/go-webauthn/webauthn/webauthn"
)

const (
	flowName     = "__Host-clusterpilot-flow"
	flowLifetime = 2 * time.Minute
)

// This service has one owner and one exact relying party. Never infer RP or
// origins from request headers. Both creating and using a key require user verification.
func newPasskeys(rp, site string) *webauthn.WebAuthn {
	timeout := webauthn.TimeoutConfig{Enforce: true, Timeout: flowLifetime}
	wa, err := webauthn.New(&webauthn.Config{
		RPID: rp, RPDisplayName: "ClusterPilot", RPOrigins: []string{site},
		AuthenticatorSelection: protocol.AuthenticatorSelection{UserVerification: protocol.VerificationRequired},
		Timeouts:               webauthn.TimeoutsConfig{Login: timeout, Registration: timeout},
	})
	if err != nil {
		panic(err)
	}
	return wa
}

var passkeys = newPasskeys(host, origin)

type ceremony struct {
	register, remember bool
	account            hash
	session            webauthn.SessionData
}

func (s *sessions) begin(login, previousFlow string, register, remember bool, now time.Time) (any, string, error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	current, signedIn := s.lookup(login, now)
	if register {
		if !signedIn {
			return nil, "", errDenied
		}
		if !now.Before(current.verifiedUntil) {
			return nil, "", errVerify
		}
		if len(s.state.Keys) >= maxKeys {
			return nil, "", errFull
		}
	}
	delete(s.pending, digest(previousFlow))
	for id, request := range s.pending {
		if !now.Before(request.session.Expires) {
			delete(s.pending, id)
		}
	}
	if len(s.pending) >= 256 {
		return nil, "", errLimited
	}
	var options any
	var challenge *webauthn.SessionData
	var err error
	if register {
		options, challenge, err = passkeys.BeginRegistration(&s.state,
			webauthn.WithResidentKeyRequirement(protocol.ResidentKeyRequirementRequired),
			webauthn.WithExclusions(webauthn.Credentials(s.state.WebAuthnCredentials()).CredentialDescriptors()),
			webauthn.WithExtensions(webauthn.WithExtensionCredProps()))
	} else {
		// A discoverable request discloses no account identifiers, key IDs or key count.
		options, challenge, err = passkeys.BeginDiscoverableLogin()
	}
	if err != nil {
		return nil, "", err
	}
	flow := randomID(32)
	s.pending[digest(flow)] = ceremony{register: register, remember: remember, account: current.Digest, session: *challenge}
	return options, flow, nil
}

func (s *sessions) finish(login, flow, name string, register bool, raw []byte, now time.Time) (token string, remember bool, err error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	id := digest(flow)
	c, found := s.pending[id]
	delete(s.pending, id)
	current, signedIn := s.lookup(login, now)
	if !found || register != c.register || !now.Before(c.session.Expires) || current.Digest != c.account {
		return "", false, errDenied
	}
	next := s.state.active(now)
	if register {
		if !signedIn || !now.Before(current.verifiedUntil) {
			return "", false, errVerify
		}
		if len(next.Keys) >= maxKeys {
			return "", false, errFull
		}
		parsed, err := protocol.ParseCredentialCreationResponseBytes(raw)
		if err != nil {
			return "", false, errDenied
		}
		cred, err := passkeys.CreateCredential(&next, c.session, parsed)
		if err != nil || next.credentialIndex(cred.ID) != -1 {
			return "", false, errDenied
		}
		next.Keys = append(next.Keys, passkey{entry: entry{ID: randomID(16), Name: name, Created: now}, Credential: *cred})
		return "", false, s.commit(next)
	}
	parsed, err := protocol.ParseCredentialRequestResponseBytes(raw)
	if err != nil {
		return "", false, errDenied
	}
	lookup := func(rawID, userHandle []byte) (webauthn.User, error) {
		if !bytes.Equal(userHandle, next.Handle) || next.credentialIndex(rawID) == -1 {
			return nil, errDenied
		}
		return &next, nil
	}
	_, cred, err := passkeys.ValidatePasskeyLogin(lookup, c.session, parsed)
	if err != nil || cred.Authenticator.CloneWarning {
		return "", false, errDenied
	}
	index := next.credentialIndex(cred.ID)
	if index < 0 {
		return "", false, errDenied
	}
	next.Keys[index].Credential = *cred
	token, err = s.start(next, signIn{login, name, c.remember}, next.Keys[index].ID, now)
	return token, c.remember, err
}
