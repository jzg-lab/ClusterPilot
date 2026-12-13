package main

import (
	"bytes"
	"context"
	"crypto/tls"
	"crypto/x509"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"log"
	"net"
	"net/http"
	"net/url"
	"os"
	"slices"
	"strings"
	"time"
)

type agentConfig struct {
	ProjectNodes  map[string][]string `json:"project_nodes,omitempty"`
	TokenFile     string              `json:"token_file"`
	Nodes         []string            `json:"nodes"`
	ResourceNodes []string            `json:"resource_nodes,omitempty"`
}

type nodeConfig struct {
	DiscardIdleBeforeRead bool              `json:"discard_idle_before_read,omitempty"`
	AgentTokens           map[string]string `json:"agent_token_files,omitempty"`
	PrivateIP             string            `json:"private_ip,omitempty"`
	Kind                  string            `json:"kind,omitempty"`
	Location              string            `json:"location,omitempty"`
	Endpoint              string            `json:"endpoint"`
	CAFile                string            `json:"ca_file"`
	MembershipFile        string            `json:"membership_file,omitempty"`
	TokenFile             string            `json:"token_file"`
}

type controllerConfig struct {
	DeviceRoster       *rosterConfig          `json:"device_roster,omitempty"`
	ReadWindows        []windowPlan           `json:"read_windows,omitempty"`
	ReadWindowSeedFile string                 `json:"read_window_seed_file,omitempty"`
	Source             string                 `json:"source,omitempty"`
	InventoryTokenFile string                 `json:"inventory_token_file,omitempty"`
	Listen             string                 `json:"listen"`
	Audit              string                 `json:"audit_file"`
	Agents             map[string]agentConfig `json:"agents"`
	Nodes              map[string]nodeConfig  `json:"nodes"`
}

type listenerConfig struct {
	Listen    string `json:"listen"`
	Audit     string `json:"audit_file"`
	TokenFile string `json:"token_file"`
	CertFile  string `json:"cert_file"`
	KeyFile   string `json:"key_file"`
}

func loadConfig(path string, config any) error {
	data, err := os.ReadFile(path)
	if err != nil {
		return err
	}
	decoder := json.NewDecoder(bytes.NewReader(data))
	decoder.DisallowUnknownFields()
	if err := decoder.Decode(config); err != nil {
		return err
	}
	if err := decoder.Decode(new(any)); err != io.EOF {
		return errors.New("expected one JSON configuration")
	}
	return nil
}

func readToken(path string) (string, error) {
	data, err := os.ReadFile(path)
	if err != nil {
		return "", err
	}
	token := strings.TrimSpace(string(data))
	if !isHex(token, 32) {
		return "", errors.New("token file must contain 32 random bytes encoded as 64 hex characters")
	}
	return token, nil
}

func isHex(value string, size int) bool {
	if len(value) != size*2 {
		return false
	}
	_, err := hex.DecodeString(value)
	return err == nil
}

func validID(name string) bool {
	return len(name) > 0 && len(name) <= 64 &&
		strings.IndexFunc(name, func(c rune) bool {
			return !(c >= 'a' && c <= 'z' || c >= 'A' && c <= 'Z' ||
				c >= '0' && c <= '9' || c == '-' || c == '_')
		}) == -1
}

func (config controllerConfig) handler(audit *journal) (http.Handler, error) {
	c, err := config.controller(audit)
	if err != nil {
		return nil, err
	}
	return c.handler(), nil
}

func (config controllerConfig) controller(audit *journal) (*controller, error) {
	if config.Source == "" {
		config.Source = "A"
	}
	if !validID(config.Source) {
		return nil, errors.New("invalid source")
	}
	nodes := make(map[string]upstream, len(config.Nodes))
	agents := make(map[string]agent, len(config.Agents))
	tokens := make(map[string]bool)
	loadToken := func(path string) (string, error) {
		token, err := readToken(path)
		if err != nil {
			return "", err
		}
		if tokens[token] {
			return "", errors.New("each agent and node must use a distinct token")
		}
		tokens[token] = true
		return token, nil
	}
	for name, target := range config.Nodes {
		if !validID(name) {
			return nil, fmt.Errorf("invalid node ID %q", name)
		}
		if config.Source != "A" && target.AgentTokens == nil {
			return nil, fmt.Errorf("node %q: peer callers require per-agent identities", name)
		}
		node, err := newUpstream(target, loadToken)
		if err != nil {
			return nil, fmt.Errorf("node %q: %w", name, err)
		}
		for a := range node.agentTokens {
			if _, ok := config.Agents[a]; !ok {
				return nil, fmt.Errorf("node %q: unknown caller %q", name, a)
			}
		}
		nodes[name] = node
	}
	for name, config := range config.Agents {
		if !validID(name) {
			return nil, fmt.Errorf("invalid agent ID %q", name)
		}
		token, err := loadToken(config.TokenFile)
		if err != nil {
			return nil, fmt.Errorf("agent %q: %w", name, err)
		}
		grants := slices.Clone(config.Nodes)
		resources := slices.Clone(config.ResourceNodes)
		permitted := slices.Concat(grants, resources)
		projects := make(map[string][]string)
		for id, targets := range config.ProjectNodes {
			if !validID(id) || len(targets) == 0 {
				return nil, fmt.Errorf("agent %q: invalid project grant", name)
			}
			copies := slices.Clone(targets)
			slices.Sort(copies)
			projects[id] = slices.Compact(copies)
			for _, target := range projects[id] {
				if nodes[target].agentTokens == nil && name != "management" {
					return nil, fmt.Errorf("agent %q: project reads require a distinct service identity", name)
				}
				permitted = append(permitted, target)
			}
		}
		for _, node := range permitted {
			if up, found := nodes[node]; found && up.agentTokens != nil && up.agentTokens[name] == "" {
				return nil, fmt.Errorf("agent %q: missing service identity for %q", name, node)
			}
			if _, found := nodes[node]; !found {
				return nil, fmt.Errorf("agent %q: unknown node %q", name, node)
			}
		}
		slices.Sort(grants)
		slices.Sort(resources)
		agents[name] = agent{token: token, nodes: slices.Compact(grants), resourceNodes: slices.Compact(resources), projectNodes: projects}
	}
	var inventoryToken string
	if config.InventoryTokenFile != "" {
		var err error
		inventoryToken, err = loadToken(config.InventoryTokenFile)
		if err != nil {
			return nil, fmt.Errorf("inventory credential: %w", err)
		}
	}
	c := &controller{source: config.Source, agents: agents, nodes: nodes, audit: audit, inventoryToken: inventoryToken}
	if err := c.prepareWindows(config, loadToken); err != nil {
		return nil, err
	}
	if err := c.prepareRoster(config.DeviceRoster); err != nil {
		return nil, err
	}
	return c, nil
}

func newUpstream(config nodeConfig, loadToken func(string) (string, error)) (upstream, error) {
	endpoint, err := url.Parse(config.Endpoint)
	if err != nil || endpoint.Scheme != "https" || endpoint.Hostname() == "" ||
		endpoint.User != nil || (endpoint.Path != "" && endpoint.Path != "/") ||
		endpoint.ForceQuery || endpoint.RawQuery != "" || endpoint.Fragment != "" {
		return upstream{}, errors.New("endpoint must be an HTTPS origin")
	}
	var token string
	var perAgent map[string]string
	if config.AgentTokens == nil {
		token, err = loadToken(config.TokenFile)
		if err != nil {
			return upstream{}, err
		}
	} else {
		if config.TokenFile != "" {
			return upstream{}, errors.New("choose either a legacy service token or per-agent identities")
		}
		perAgent = make(map[string]string)
		for id, file := range config.AgentTokens {
			value, err := loadToken(file)
			if err != nil {
				return upstream{}, err
			}
			perAgent[id] = value
		}
	}
	switch config.Kind {
	case "", "server", "desktop", "laptop":
	default:
		return upstream{}, errors.New("invalid device kind")
	}
	pem, err := os.ReadFile(config.CAFile)
	if err != nil {
		return upstream{}, err
	}
	roots := x509.NewCertPool()
	if !roots.AppendCertsFromPEM(pem) {
		return upstream{}, errors.New("ca_file must contain a PEM certificate")
	}
	endpoint.Path = "/v1/hostname"
	endpoint.RawPath = ""
	transport := http.DefaultTransport.(*http.Transport).Clone()
	transport.Proxy = nil
	// Dial the configured private address without an online DNS dependency.
	// Keep the URL hostname for TLS verification.
	if config.PrivateIP != "" {
		ip := net.ParseIP(config.PrivateIP)
		if ip == nil || !(ip.IsPrivate() || ip.IsLoopback()) {
			return upstream{}, errors.New("invalid private_ip")
		}
		port := endpoint.Port()
		if port == "" {
			port = "443"
		}
		addr := net.JoinHostPort(ip.String(), port)
		d := net.Dialer{Timeout: 6 * time.Second}
		transport.DialContext = func(ctx context.Context, network, _ string) (net.Conn, error) {
			return d.DialContext(ctx, network, addr)
		}
	}
	transport.TLSClientConfig = &tls.Config{RootCAs: roots, MinVersion: tls.VersionTLS12}
	client := &http.Client{
		Transport: newTargetTransport(transport),
		Timeout:   readTimeout,
		CheckRedirect: func(*http.Request, []*http.Request) error {
			return http.ErrUseLastResponse
		},
	}
	return upstream{
		agentTokens: perAgent, kind: config.Kind, location: config.Location, privateIP: config.PrivateIP,
		url: endpoint.String(), token: token, client: client, membershipFile: config.MembershipFile,
		discardIdleBeforeRead: config.DiscardIdleBeforeRead,
	}, nil
}

func listeningServer(address string, loopback bool) (*http.Server, error) {
	host, port, err := net.SplitHostPort(address)
	if err != nil || port == "" {
		return nil, errors.New("listen must be an explicit IP address and port")
	}
	ip := net.ParseIP(host)
	if ip == nil || ip.IsUnspecified() || (loopback && !ip.IsLoopback()) {
		return nil, errors.New("listen must be a concrete IP address (loopback for the controller)")
	}
	return &http.Server{
		Addr:              address,
		ReadHeaderTimeout: 3 * time.Second,
		ReadTimeout:       5 * time.Second,
		WriteTimeout:      10 * time.Second,
		IdleTimeout:       30 * time.Second,
		MaxHeaderBytes:    16 << 10,
		TLSConfig:         &tls.Config{MinVersion: tls.VersionTLS12},
	}, nil
}

func run(args []string) error {
	if len(args) != 2 {
		return errors.New("usage: clusterpilot controller|node|executor CONFIG.json")
	}
	role, path := args[0], args[1]
	switch role {
	case "read-keygen":
		return generateWindowKey(path)
	case "executor":
		return runExecutor(path)
	case "controller":
		var config controllerConfig
		if err := loadConfig(path, &config); err != nil {
			return err
		}
		server, err := listeningServer(config.Listen, true)
		if err != nil {
			return err
		}
		audit, err := openJournal(config.Audit)
		if err != nil {
			return err
		}
		defer audit.Close()
		c, err := config.controller(audit)
		if err != nil {
			return err
		}
		listener, err := net.Listen("tcp", server.Addr)
		if err != nil {
			return err
		}
		defer listener.Close()
		server.Handler = c.handler()
		stop := c.runWindows()
		defer stop()
		stopRoster := c.runRoster()
		defer stopRoster()
		log.Printf("controller listening on %s", server.Addr)
		return server.Serve(listener)
	case "node":
		var config listenerConfig
		if err := loadConfig(path, &config); err != nil {
			return err
		}
		server, err := listeningServer(config.Listen, false)
		if err != nil {
			return err
		}
		token, err := readToken(config.TokenFile)
		if err != nil {
			return err
		}
		audit, err := openJournal(config.Audit)
		if err != nil {
			return err
		}
		defer audit.Close()
		server.Handler = nodeHandler(token, audit)
		log.Printf("node listening on %s", server.Addr)
		return server.ListenAndServeTLS(config.CertFile, config.KeyFile)
	default:
		return errors.New("usage: clusterpilot controller|node|executor CONFIG.json")
	}
}

func main() {
	if err := run(os.Args[1:]); err != nil {
		log.Fatal(err)
	}
}
