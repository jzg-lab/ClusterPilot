package main

import (
	"context"
	"errors"
	"fmt"
	"os"
	"os/exec"
	"os/signal"
	"path/filepath"
	"runtime"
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
	// A live supervisor can still have a recent ready record from before
	// retirement. Validate the signed identity even on idempotent starts.
	cfg, err := a.config()
	if err != nil {
		return err
	}
	if _, err = a.snapshot(cfg); err != nil {
		return err
	}
	active, err := a.running()
	if err != nil {
		return err
	}
	if !active {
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
	if err == nil {
		_, err = a.snapshot(cfg)
	}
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
	if err != nil {
		return err
	}
	if !running {
		return a.confirmStopped()
	}
	if err = save(a.path("stop"), true); err != nil {
		return err
	}
	deadline := time.Now().Add(22 * time.Second)
	for {
		active, err := a.running()
		if err != nil {
			return err
		}
		if !active {
			return a.confirmStopped()
		}
		if time.Now().After(deadline) {
			return errors.New("service has not stopped")
		}
		time.Sleep(100 * time.Millisecond)
	}
}

func (a app) confirmStopped() error {
	// A service manager may already be starting another copy after a crash.
	// Keep exclusive ownership through kernel inspection and cleanup.
	f, err := lock(a.path("service.lock"))
	if err != nil {
		return err
	}
	defer f.Close()
	return a.confirmStoppedWith(a.confirmNativeFilterStopped)
}

func (a app) confirmStoppedWith(confirmFilter func() error) error {
	filterErr := confirmFilter()
	var h health
	if err := load(a.path("service.json"), &h); err != nil {
		if os.IsNotExist(err) {
			return filterErr
		}
		return errors.Join(errors.New("could not confirm node service shutdown"), filterErr)
	}
	if h.State != "stopped" {
		return errors.Join(errors.New("node service exited without confirming shutdown; inspect status"), filterErr)
	}
	return filterErr
}

func (a app) confirmNativeFilterStopped() error {
	if _, err := os.Lstat(a.path("device", "config.json")); err != nil {
		if os.IsNotExist(err) {
			return nil
		}
		return errors.New("could not confirm native filter cleanup")
	}
	cfg, err := a.config()
	if err != nil {
		return errors.New("could not inspect node configuration after shutdown")
	}
	if !cfg.Native {
		return nil
	}
	if err = (&guard{}).stop(cfg); err != nil {
		return errors.New("native overlay filter cleanup is unconfirmed")
	}
	return nil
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

func (a app) run(info installation) (runErr error) {
	// Linux delivers Pdeathsig when the creating thread exits. Keep this
	// thread alive until both supervised processes have been reaped.
	if runtime.GOOS == "linux" {
		runtime.LockOSThread()
		defer runtime.UnlockOSThread()
	}
	f, err := lock(a.path("service.lock"))
	if err != nil {
		return err
	}
	defer f.Close()
	signals := make(chan os.Signal, 2)
	signal.Notify(signals, syscall.SIGTERM, os.Interrupt, syscall.SIGHUP)
	defer signal.Stop(signals)
	t := &session{}
	var cfg config
	var discovery coldDiscovery
	stop := func() error {
		t.stop()
		if err := t.filter.stop(cfg); err != nil {
			_ = a.audit("filter_cleanup", report{"confirmed": false})
			return err
		}
		return nil
	}
	cfg, err = a.config()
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
	defer func() {
		if cleanupErr := stop(); cleanupErr != nil {
			_ = record("failed", previous.Version, "filter_cleanup_unconfirmed")
			runErr = errors.Join(runErr, cleanupErr)
		}
	}()
	tick := time.NewTicker(500 * time.Millisecond)
	defer tick.Stop()
	renewTimer := time.NewTimer(time.Second)
	defer renewTimer.Stop()
	renewalDone := make(chan error, 1)
	renewalRunning := false
	var renewalCancel context.CancelFunc
	finishRenewal := func() {
		if !renewalRunning {
			return
		}
		renewalCancel()
		<-renewalDone
		renewalRunning = false
		renewalCancel = nil
	}
	defer finishRenewal()
	for {
		requested := exists(a.path("stop"))
		if requested {
			finishRenewal()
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
			finishRenewal()
			newID := filepath.Base(dest)
			if !validRelease(newID) || dest != filepath.Join("releases", newID) {
				return errors.New("invalid current release")
			}
			next := a.at(newID)
			if _, err = next.check(info.Pin); err != nil {
				return err
			}
			if err = stop(); err != nil {
				return err
			}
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
			if e == nil && p.digest() == t.profile {
				// A signed change (e.g. naming this already-listening peer
				// as a contact) may leave the running profile identical.
				// The next forwarding delta must use that newer baseline.
				t.appliedHead = s.Status.Head.Digest
			} else if e == nil {
				a.refreshForwards(t, cfg, s, p)
			}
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
			// Preserve an unconfirmed kernel filter so the next tick can retry
			// its cleanup or verify the current signed address set before reuse.
			if cleanupErr := stop(); cleanupErr != nil {
				e = errors.Join(e, cleanupErr)
			}
			if err = record("failed", version, e.Error()); err != nil {
				return err
			}
		} else if err = record("ready", version, ""); err != nil {
			return err
		}
		select {
		case <-signals:
			finishRenewal()
			return record("stopped", version, "")
		case <-renewTimer.C:
			renewTimer.Reset(time.Minute)
			if e == nil && !renewalRunning {
				ctx, cancel := context.WithTimeout(context.Background(), renewalOperationLimit)
				renewalCancel = cancel
				renewalRunning = true
				renewalSnapshot := s
				go func(current snapshot, operation context.Context) {
					renewalDone <- a.automaticRenewalContext(operation, current)
				}(renewalSnapshot, ctx)
			}
		case <-renewalDone:
			renewalRunning = false
			if renewalCancel != nil {
				renewalCancel()
				renewalCancel = nil
			}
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
		now := time.Now().Unix()
		left := int64(expiry) - now
		result["publication_seconds_left"] = max(int64(0), left)
		result["renewal_due"] = renewalDue(int64(expiry), now)
	}
	head, ok := status["head"].(report)
	if !ok {
		return nil, errors.New("missing signed membership head")
	}
	running, err := a.running()
	if err != nil {
		return nil, err
	}
	if _, ok := status["expires_unix"].(float64); ok {
		renewal, e := a.renewalStatus(status, running, time.Now().Unix())
		if e != nil {
			return nil, e
		}
		result["automatic_renewal"] = renewal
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
