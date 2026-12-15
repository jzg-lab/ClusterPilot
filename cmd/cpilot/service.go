package main

import (
	"errors"
	"fmt"
	"os"
	"os/exec"
	"os/signal"
	"path/filepath"
	"syscall"
	"time"
)

type health struct {
	State     string `json:"state"`
	ReleaseID string `json:"release_id"`
	Version   uint64 `json:"version"`
	Checked   int64  `json:"checked_unix"`
	Reason    string `json:"reason,omitempty"`
}

func (a app) health() health {
	var h health
	if load(a.path("service.json"), &h) != nil {
		return health{State: "unknown"}
	}
	return h
}

func (a app) waitHealthy(id string, limit time.Duration) error {
	end := time.Now().Add(limit)
	for {
		running, err := a.running()
		if err != nil {
			return err
		}
		h := a.health()
		age := time.Now().Unix() - h.Checked
		if running && h.ReleaseID == id && age >= 0 && age < 8 {
			if h.State == "ready" {
				return nil
			}
			if h.State == "failed" {
				return fmt.Errorf("node failed to start: %s", h.Reason)
			}
		}
		if time.Now().After(end) {
			return errors.New("no fresh health report, inspect status")
		}
		time.Sleep(150 * time.Millisecond)
	}
}
func (a app) start() error {
	active, err := a.running()
	if err != nil {
		return err
	}
	if !active {
		if _, err = a.config(); err != nil {
			return err
		}
		if _, err = a.engine(a.netdir(), "status"); err != nil {
			return err
		}
		_ = os.Remove(a.path("stop"))
		_ = os.Remove(a.path("service.json"))
		child := exec.Command(a.exe("cpilot"), "run")
		child.Env = baseEnv
		child.Dir = a.root
		child.SysProcAttr = &syscall.SysProcAttr{Setsid: true}
		if err = child.Start(); err != nil {
			return err
		}
		if err = child.Process.Release(); err != nil {
			return err
		}
	}
	err = a.waitHealthy(filepath.Base(a.bin), 25*time.Second)
	if err != nil && !active {
		// Only undo a launch by this request. Do not stop a previously
		// running supervisor during an idempotent status check.
		if stopErr := a.stop(); stopErr != nil {
			return errors.Join(err, stopErr)
		}
	}
	return err
}

func (a app) stop() error {
	running, err := a.running()
	if err != nil || !running {
		return err
	}
	if err = save(a.path("stop"), true); err != nil {
		return err
	}
	deadline := time.Now().Add(22 * time.Second)
	for {
		active, err := a.running()
		if err != nil || !active {
			return err
		}
		if time.Now().After(deadline) {
			return errors.New("service has not stopped")
		}
		time.Sleep(100 * time.Millisecond)
	}
}

// A successful health check precedes the durable commit. If the maintenance
// process exits in between, reconcile with the last committed version even
// when no operator comes back to run another command.
func (a app) reconcile(info *installation, dest string) (string, error) {
	if dest == filepath.Join("releases", info.Active) {
		return dest, nil
	}
	f, err := lock(a.path("admin.lock"))
	if err == errBusy {
		return dest, nil
	}
	if err != nil {
		return "", err
	}
	defer f.Close()
	current, err := a.metadata()
	if err != nil || current.Removed || current.Pin != info.Pin {
		return "", errors.New("installation changed, cannot resume service")
	}
	if err = a.recoverLink(current); err != nil {
		return "", err
	}
	*info = current
	return filepath.Join("releases", current.Active), nil
}

func (a app) run(info installation) error {
	f, err := lock(a.path("service.lock"))
	if err != nil {
		return err
	}
	defer f.Close()
	signals := make(chan os.Signal, 2)
	signal.Notify(signals, syscall.SIGTERM, os.Interrupt, syscall.SIGHUP)
	defer signal.Stop(signals)
	t := &session{}
	var discovery coldDiscovery
	stop := func() {
		t.stop()
		if t.filter.clear() != nil {
			_ = a.audit("filter_cleanup", report{"confirmed": false})
		}
	}
	defer stop()
	cfg, err := a.config()
	if err != nil {
		return err
	}
	id := filepath.Base(a.bin)
	var previous health
	record := func(state string, v uint64, reason string) error {
		h := health{state, id, v, time.Now().Unix(), reason}
		if h.State == previous.State && h.Version == previous.Version && h.Reason == previous.Reason && h.Checked-previous.Checked < 3 {
			return nil
		}
		if e := save(a.path("service.json"), h); e != nil {
			return e
		}
		previous = h
		return nil
	}
	tick := time.NewTicker(500 * time.Millisecond)
	defer tick.Stop()
	for {
		requested := exists(a.path("stop"))
		if requested {
			_ = os.Remove(a.path("stop"))
			return record("stopped", 0, "")
		}
		dest, e := os.Readlink(a.path("current"))
		if e != nil {
			return e
		}
		dest, e = a.reconcile(&info, dest)
		if e != nil {
			return e
		}
		if dest != filepath.Join("releases", id) {
			newID := filepath.Base(dest)
			if !validRelease(newID) || dest != filepath.Join("releases", newID) {
				return errors.New("invalid current release")
			}
			next := a.at(newID)
			if _, err = next.check(info.Pin); err != nil {
				return err
			}
			stop()
			if err = record("switching", 0, ""); err != nil {
				return err
			}
			// The service lock closes on exec. The new copy validates its
			// own bundle, then reuses the local decision and revocation log.
			return syscall.Exec(next.exe("cpilot"), []string{"cpilot", "run"}, baseEnv)
		}
		s, e := a.snapshot(cfg)
		version := s.Status.Head.Version
		if e == nil {
			e = t.filter.update(cfg, s)
		}
		if e == nil {
			var p profile
			p, e = a.profile(cfg, s)
			if e == nil && (p.digest() != t.profile || !t.mesh.alive() || !t.engine.alive() || a.stalled(&discovery, s, p)) {
				if err = record("starting", version, ""); err != nil {
					return err
				}
				e = a.spawn(t, cfg, s, p)
			}
		}
		if e != nil {
			// Stop both processes before reporting failure. Keep watching
			// for a signed replacement, recovery or a requested rollback.
			stop()
			t.filter = guard{}
			if err = record("failed", version, e.Error()); err != nil {
				return err
			}
		} else if err = record("ready", version, ""); err != nil {
			return err
		}
		select {
		case <-signals:
			return record("stopped", version, "")
		case <-tick.C:
		}
	}
}

func (a app) status(m manifest) (report, error) {
	result := report{"state": "installed", "release": m.Serial, "platform": m.Platform}
	if !exists(a.path("device")) {
		return result, nil
	}
	cfg, err := a.config()
	if err != nil {
		return nil, err
	}
	result["device"] = cfg.Name
	result["generation"] = cfg.Generation
	result["address"] = cfg.IP
	result["native"] = cfg.Native
	result["network_pin"] = cfg.Network + "@" + cfg.Root
	if !exists(filepath.Join(a.netdir(), "00000000000000000001.decision")) {
		result["state"] = "pending_approval"
		return result, nil
	}
	status, err := a.engine(a.netdir(), "status")
	if err != nil {
		return nil, err
	}
	result["membership"] = status
	if expiry, ok := status["expires_unix"].(float64); ok {
		left := int64(expiry) - time.Now().Unix()
		result["publication_seconds_left"] = max(int64(0), left)
		result["renewal_due"] = left < 2*86400
	}
	head, ok := status["head"].(report)
	if !ok {
		return nil, errors.New("missing signed membership head")
	}
	running, err := a.running()
	if err != nil {
		return nil, err
	}
	h := a.health()
	last := time.Now().Unix() - h.Checked
	expired := false
	credentials, _ := status["expired_credentials"].([]any)
	for _, id := range credentials {
		if id == cfg.Name {
			expired = true
		}
	}
	result["running"] = running
	if running {
		result["service"] = h
	}
	switch {
	case status["enrolled"] != true:
		result["state"] = "retired"
	case status["publication_valid"] != true || expired:
		result["state"] = "expired"
	case !running:
		result["state"] = "approved_stopped"
	case h.State != "ready" || h.ReleaseID != releaseID(m) || last < 0 || last > 8 ||
		float64(h.Version) != head["version"]:
		result["state"] = "unconfirmed"
	default:
		result["state"] = "ready_local"
	}
	return result, nil
}

// Show only the local history of the fixed, synthetic check. Even if the
// last successful request was for another peer, retain its target and time.
func (a app) sampleStatus() (report, error) {
	result := report{"last_attempt": nil, "last_success": nil, "historical_only": true}
	for name, file := range map[string]string{"last_attempt": "last-sample-attempt.json", "last_success": "last-sample-sent.json"} {
		var row report
		err := load(filepath.Join(a.netdir(), file), &row)
		if os.IsNotExist(err) {
			continue
		}
		if err != nil || row["synthetic_only"] != true || row["request_id"] == nil {
			return nil, errors.New("invalid sample history")
		}
		result[name] = row
	}
	return result, nil
}
