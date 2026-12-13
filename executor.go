package main

import (
	"context"
	"errors"
	"net/http"
	"slices"
	"sync"
	"time"
)

// The first deployment has one management Agent. Bootstrap grants belong to
// the executor's administrator and are independent of the controller's grants.
type executorConfig struct {
	Listen         string                     `json:"listen"`
	Audit          string                     `json:"audit_file"`
	Agent          string                     `json:"agent"`
	TokenFile      string                     `json:"token_file"`
	BootstrapNodes []string                   `json:"bootstrap_nodes"`
	Targets        map[string]bootstrapTarget `json:"targets,omitempty"`
}

func runExecutor(path string) error {
	var config executorConfig
	if err := loadConfig(path, &config); err != nil {
		return err
	}
	if !validID(config.Agent) {
		return errors.New("invalid executor agent ID")
	}
	for _, node := range config.BootstrapNodes {
		if !validID(node) {
			return errors.New("invalid bootstrap node ID")
		}
	}
	for node, target := range config.Targets {
		if !validID(node) || !target.valid() {
			return errors.New("invalid executor target")
		}
	}
	server, err := listeningServer(config.Listen, true)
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
	server.WriteTimeout = 4 * time.Minute
	server.Handler = config.handler(token, audit)
	return server.ListenAndServe()
}

func (config executorConfig) handler(token string, audit *journal) http.Handler {
	mux := http.NewServeMux()
	var installing sync.Mutex
	mux.HandleFunc("POST /v1/nodes/{node}/bootstrap", func(w http.ResponseWriter, r *http.Request) {
		target := r.PathValue("node")
		// The caller supplies only a node ID. Addresses and machine credentials
		// belong to the operator. Never accept them in the path, query or body.
		if !validID(target) || r.ContentLength != 0 || r.URL.RawQuery != "" {
			respond(w, http.StatusBadRequest, failure{Error: "invalid_request"})
			return
		}
		id, ok := newRequestID(w)
		if !ok {
			return
		}
		entry := event{RequestID: id, Node: target, Action: "bootstrap", Result: "unauthenticated"}
		status := http.StatusUnauthorized
		if authenticated(r, token) {
			entry.Agent = config.Agent
			entry.Result, status = "forbidden", http.StatusForbidden
			if slices.Contains(config.BootstrapNodes, target) {
				entry.Result, status = "bootstrap_unavailable", http.StatusNotImplemented
				if candidate, found := config.Targets[target]; found {
					if !installing.TryLock() {
						entry.Result, status = "bootstrap_busy", http.StatusConflict
					} else {
						defer installing.Unlock()
						ctx, cancel := context.WithTimeout(r.Context(), 200*time.Second)
						defer cancel()
						entry.Result, status = candidate.enroll(ctx, &entry)
					}
				}
			}
		}
		if record(w, audit, &entry) {
			if status == http.StatusOK {
				respond(w, status, entry)
				return
			}
			respond(w, status, failure{Error: entry.Result, Node: target, RequestID: id})
		}
	})
	return mux
}
