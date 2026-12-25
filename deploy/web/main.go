// ClusterPilot's HTTPS owner entry point. The local UI remains bound to loopback.
package main

import (
	"context"
	"crypto/tls"
	"errors"
	"fmt"
	"io"
	"log"
	"net"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"time"

	"golang.org/x/crypto/acme/autocert"
	"golang.org/x/net/netutil"
)

const (
	host        = "cluster.aglearn.ai"
	origin      = "https://" + host
	localUI     = "http://127.0.0.1:7412"
	controlPath = "/run/clusterpilot-web/owner.sock"
)

// Control is a distinct server on a mode-0600 Unix socket in a private runtime
// directory. Nothing on the TCP listeners can issue codes or reset all devices.
func (s *sessions) control(w http.ResponseWriter, r *http.Request) {
	w.Header().Set("Cache-Control", "no-store")
	if r.Method != "POST" {
		http.NotFound(w, r)
		return
	}
	switch r.URL.Path {
	case "/issue":
		fmt.Fprintln(w, s.issue(time.Now()))
	case "/handoff":
		fmt.Fprintln(w, s.handoff(time.Now()))
	case "/revoke-all":
		if s.revokeAll() != nil {
			http.Error(w, "cannot save revocation", 503)
			return
		}
		fmt.Fprintln(w, "ok")
	default:
		http.NotFound(w, r)
	}
}

func admin(command string) error {
	if command != "issue" && command != "handoff" && command != "revoke-all" {
		return errors.New("usage: clusterpilot-web serve|issue|handoff|revoke-all")
	}
	client := &http.Client{Transport: &http.Transport{
		DialContext: func(ctx context.Context, network, addr string) (net.Conn, error) {
			return (&net.Dialer{}).DialContext(ctx, "unix", controlPath)
		}}, Timeout: 4 * time.Second}
	res, err := client.Post("http://localhost/"+command, "text/plain", nil)
	if err != nil {
		return err
	}
	defer res.Body.Close()
	if res.StatusCode != 200 {
		return errors.New("local control unavailable")
	}
	_, err = io.Copy(os.Stdout, io.LimitReader(res.Body, 64))
	return err
}

func httpEntry(cert *autocert.Manager) http.Handler {
	redirect := http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Method != "GET" && r.Method != "HEAD" {
			http.Error(w, "HTTPS required", 400)
			return
		}
		w.Header().Set("Cache-Control", "no-store")
		w.Header().Set("Location", origin+"/")
		w.WriteHeader(http.StatusMovedPermanently)
	})
	acme := cert.HTTPHandler(redirect)
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Host != host && r.Host != host+":80" {
			http.NotFound(w, r)
			return
		}
		acme.ServeHTTP(w, r)
	})
}

func server(h http.Handler) *http.Server {
	return &http.Server{Handler: h, ReadHeaderTimeout: 8 * time.Second, ReadTimeout: 15 * time.Second,
		WriteTimeout: 75 * time.Second, IdleTimeout: 60 * time.Second, MaxHeaderBytes: 16384,
		ErrorLog: log.New(io.Discard, "", 0)}
}

func run() error {
	if len(os.Args) == 3 && (os.Args[1] == "rescue" || os.Args[1] == "witness" || os.Args[1] == "restore") {
		return serveRescue(os.Args[1], os.Args[2])
	}
	if len(os.Args) == 6 && os.Args[1] == "service-changed" {
		return sendChange(eventSocket, os.Args[2], os.Args[3], os.Args[4], os.Args[5])
	}
	if len(os.Args) != 2 {
		return errors.New("use serve, issue, handoff or revoke-all")
	}
	if os.Args[1] != "serve" {
		return admin(os.Args[1])
	}
	ip := net.ParseIP(os.Getenv("CP_WEB_BIND"))
	if ip == nil || ip.To4() == nil || ip.IsUnspecified() {
		return errors.New("CP_WEB_BIND needs a dedicated IPv4 address")
	}
	token, err := os.ReadFile(filepath.Join(os.Getenv("CREDENTIALS_DIRECTORY"), "owner"))
	if err != nil {
		return err
	}
	secret := strings.TrimSpace(string(token))
	if len(secret) < 32 || strings.ContainsAny(secret, "\r\n") {
		return errors.New("owner credential unavailable")
	}
	gate := newGateway(localUI, secret)
	if dir := os.Getenv("CP_PAIR_DIR"); dir != "" {
		gate.pairing, err = loadPairing(dir, host)
		if err != nil {
			log.Print("device pairing disabled, check approved bundle and pairing settings")
		}
	}
	if err := gate.enableServices(); err != nil {
		// A broken or unreadable schedule must never restore unattended
		// access by default or take down the owner's ordinary read-only UI.
		log.Print("service inventory disabled, check enrollment and private schedule: ", err)
	}
	if file := os.Getenv("CP_HARNESS_CONFIG"); file != "" {
		if gate.enableHarness(file) != nil {
			log.Print("project MCP disabled, check approved workspace and scopes")
		}
	}
	if file := os.Getenv("CP_RECOVERY_CONFIG"); file != "" {
		if err := gate.prepareBackups(file); err != nil {
			log.Print("recovery disabled, check approved destinations and plan")
		} else {
			go gate.backup.loop()
		}
	}
	// Optional comparison channel, independent of the live v1 pilot.
	gate.roster = loadRoster("/etc/clusterpilot/roster-pin.json",
		"/var/lib/clusterpilot-web/roster-state.json", "/etc/clusterpilot/roster-next.signed")
	registry := "/etc/clusterpilot/links-registry.json"
	if _, statErr := os.Lstat(registry); !errors.Is(statErr, os.ErrNotExist) {
		// A problem with link management must not take down login or queries.
		gate.network, err = loadNetwork(registry, "/var/lib/clusterpilot-web/links-policy.json")
		if err != nil {
			log.Print("network settings unavailable, check registry and saved policy")
		} else {
			gate.network.evidenceFile = "/run/clusterpilot-web/admission-proof.json"
			gate.network.admissionFile = "/run/clusterpilot-admission-monitor/status.json"
			gate.network.publisher = loadPublishers("/var/lib/clusterpilot-web/publishers.json", "/run/clusterpilot-publication/approved.signed")
			gate.network.readFile = "/run/clusterpilot-read-status/status.json"
			gate.network.exitDir = "/etc/clusterpilot/exit"
		}
	}
	if err = gate.sessions.openState("/var/lib/clusterpilot-web/owner.json"); err != nil {
		return err
	}
	ctrl, err := net.Listen("unix", controlPath)
	if err != nil {
		return err
	}
	defer ctrl.Close()
	if err = os.Chmod(controlPath, 0600); err != nil {
		return err
	}
	tlsSocket, err := net.Listen("tcp4", net.JoinHostPort(ip.String(), "443"))
	if err != nil {
		return err
	}
	defer tlsSocket.Close()
	cert := &autocert.Manager{Prompt: autocert.AcceptTOS, Cache: autocert.DirCache("/var/lib/clusterpilot-web/acme"),
		HostPolicy: autocert.HostWhitelist(host)}
	failures := make(chan error, 3)
	plain, err := net.Listen("tcp4", net.JoinHostPort(ip.String(), "80"))
	if err == nil {
		defer plain.Close()
		redirect := server(httpEntry(cert))
		go func() { failures <- redirect.Serve(netutil.LimitListener(plain, 48)) }()
	} else {
		// Another HTTP service can own port 80. TLS-ALPN-01 remains available.
		log.Print("HTTP listener unavailable, serving HTTPS only")
	}
	web := server(gate)
	web.TLSConfig = cert.TLSConfig()
	web.TLSConfig.MinVersion = tls.VersionTLS12
	go func() { failures <- server(http.HandlerFunc(gate.sessions.control)).Serve(ctrl) }()
	go func() { failures <- web.ServeTLS(netutil.LimitListener(tlsSocket, 160), "", "") }()
	log.Print("ClusterPilot owner entry ready for " + host)
	return <-failures
}

func main() {
	if err := run(); err != nil {
		log.Fatal(err)
	}
}
