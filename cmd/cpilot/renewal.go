package main

import (
	"context"
	"encoding/hex"
	"errors"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"time"
)

const renewalWindow = 48 * time.Hour
const renewalOperationLimit = 130 * time.Second

type renewalRetry struct {
	LastHead        string `json:"last_head"`
	LastAttemptUnix int64  `json:"last_attempt_unix"`
	RetryAtUnix     int64  `json:"retry_at_unix"`
	Failures        uint8  `json:"failures"`
	LastFailure     string `json:"last_failure,omitempty"`
}

func renewalDeadline(s snapshot, now int64) bool {
	return s.Status.Live && s.Status.Enrolled && s.manager() && s.Status.Head.Version > 0 &&
		s.Status.Head.Digest != "" && s.Plan.Expires > now &&
		renewalDue(s.Plan.Expires, now)
}

func renewalDue(expires, now int64) bool {
	left := expires - now
	return left > 0 && left <= int64(renewalWindow.Seconds())
}

func renewalBackoff(failures uint8) time.Duration {
	if failures == 0 {
		return time.Minute
	}
	shift := min(failures-1, uint8(9))
	d := time.Minute * time.Duration(1<<shift)
	return min(d, 6*time.Hour)
}

func renewalAfterFailure(retry renewalRetry, now int64) renewalRetry {
	if retry.Failures < ^uint8(0) {
		retry.Failures++
	}
	retry.LastAttemptUnix = now
	retry.RetryAtUnix = now + int64(renewalBackoff(retry.Failures).Seconds())
	return retry
}

func renewalInitialDelay(device, head string) (time.Duration, error) {
	sum := sha([]byte(device + ":" + head))
	digest, err := hex.DecodeString(sum[:8])
	if err != nil {
		return 0, errors.New("invalid renewal jitter digest")
	}
	offset := int(digest[0])<<24 | int(digest[1])<<16 | int(digest[2])<<8 | int(digest[3])
	return time.Duration(offset%300+1) * time.Second, nil
}

func (a app) deferRenewal(path string, retry renewalRetry, now time.Time, cause error) error {
	retry = renewalAfterFailure(retry, now.Unix())
	retry.LastFailure = renewalFailureClass(cause)
	if err := save(path, retry); err != nil {
		return err
	}
	return cause
}

func (a app) automaticRenewal(s snapshot) error {
	return a.automaticRenewalContext(context.Background(), s)
}

func (a app) automaticRenewalContext(ctx context.Context, s snapshot) error {
	now := time.Now()
	if !renewalDeadline(s, now.Unix()) {
		return nil
	}
	path := a.path("automatic-renewal.json")
	var retry renewalRetry
	if err := load(path, &retry); err != nil {
		if !os.IsNotExist(err) {
			if err := quarantineRenewalState(path, now); err != nil {
				return err
			}
			retry.LastFailure = "state_reset_after_corruption"
		}
	}
	head := s.Status.Head.Digest
	if retry.LastHead != head {
		reset := retry.LastHead == "" && retry.LastFailure == "state_reset_after_corruption"
		retry = renewalRetry{LastHead: head}
		if reset {
			retry.LastFailure = "state_reset_after_corruption"
		}
		// Managers start at different times, reducing simultaneous renewal
		// proposals while keeping the delay bounded and reproducible.
		delay, err := renewalInitialDelay(s.Status.Device, head)
		if err != nil {
			return err
		}
		retry.RetryAtUnix = now.Add(delay).Unix()
		return save(path, retry)
	}
	if !renewalAttemptDue(s, retry, now.Unix()) {
		return nil
	}
	proposal, err := a.beginRenewal()
	if err != nil {
		if err == errBusy {
			retry.RetryAtUnix = now.Add(time.Minute).Unix()
			retry.LastFailure = "maintenance_busy"
			return save(path, retry)
		}
		return a.deferRenewal(path, retry, now, err)
	}
	defer proposal.Close()
	// Rust verifies the exact signed parent under its store lock, generates
	// an expiry-only change and rechecks the quorum's accepted value.
	operation, cancel := context.WithDeadline(ctx, time.Unix(s.Plan.Expires, 0))
	defer cancel()
	result, changeErr := a.engineContext(operation, a.netdir(), "auto-renew",
		strconv.FormatUint(s.Status.Head.Version, 10), head)
	if errors.Is(ctx.Err(), context.Canceled) {
		// During stop or upgrade the next process will inspect the durable
		// head. An interrupted attempt is not evidence that a vote failed.
		return ctx.Err()
	}
	current, statusErr := a.engineContext(ctx, a.netdir(), "status")
	if statusErr == nil {
		if event, fields := renewalEvent(s, result, current); event != "" {
			return errors.Join(a.audit(event, fields), clearRenewalState(path))
		}
	}
	retry = renewalAfterFailure(retry, time.Now().Unix())
	retry.LastAttemptUnix = now.Unix()
	switch {
	case result["outcome"] == "manual_recovery_required":
		retry.LastFailure = "manual_recovery_required"
	case operation.Err() != nil || renewalFailureClass(changeErr) == "operation_timed_out":
		retry.LastFailure = "operation_timed_out"
	case changeErr != nil:
		retry.LastFailure = "proposal_or_quorum_failed"
	case statusErr != nil:
		retry.LastFailure = "decision_readback_failed"
	default:
		retry.LastFailure = "decision_not_advanced"
	}
	if err := save(path, retry); err != nil {
		return err
	}
	return errors.New("renewal not confirmed: " + retry.LastFailure)
}

// Take locks in the same order as the operator. Release admin.lock before
// any network I/O so status, sample and stop do not wait for a slow vote.
func (a app) beginRenewal() (*os.File, error) {
	admin, err := lock(a.path("admin.lock"))
	if err != nil {
		return nil, err
	}
	defer admin.Close()
	return lock(a.path("proposal.lock"))
}

func renewalEvent(s snapshot, result, current report) (string, report) {
	readback, _ := current["head"].(report)
	version, _ := readback["version"].(float64)
	digest, _ := readback["digest"].(string)
	expiry, _ := current["expires_unix"].(float64)
	if version <= float64(s.Status.Head.Version) || digest == "" || digest == s.Status.Head.Digest || expiry <= 0 {
		return "", nil
	}
	event := "automatic_renewal_observed"
	fields := report{"version": version, "head_digest": digest, "expires_unix": int64(expiry),
		"previous_digest": s.Status.Head.Digest, "extended": int64(expiry) > s.Plan.Expires}
	decided, _ := result["decided"].(report)
	if version == float64(s.Status.Head.Version+1) && decided["version"] == version &&
		decided["digest"] == digest && int64(expiry) > s.Plan.Expires {
		fields["approved_by"] = result["approved_by"]
		switch result["outcome"] {
		case "committed":
			if result["approved_by"] == s.Status.Device {
				event = "automatic_renewal_committed"
			}
		case "recovered_previous":
			event = "automatic_renewal_recovered"
		}
	}
	return event, fields
}

func renewalFailureClass(err error) string {
	switch {
	case errors.Is(err, errBusy):
		return "maintenance_busy"
	case err != nil && strings.HasPrefix(err.Error(), "timed out"):
		return "operation_timed_out"
	default:
		return "renewal_attempt_failed"
	}
}

func clearRenewalState(path string) error {
	err := os.Remove(path)
	if os.IsNotExist(err) {
		return nil
	}
	if err != nil {
		return errors.New("could not clear completed renewal state")
	}
	if err = syncDir(filepath.Dir(path)); err != nil {
		return errors.New("could not persist cleared renewal state")
	}
	return nil
}

func quarantineRenewalState(path string, now time.Time) error {
	backup := path + ".corrupt-" + strconv.FormatInt(now.UnixNano(), 10)
	if err := os.Rename(path, backup); err != nil {
		return errors.New("could not preserve unreadable renewal state")
	}
	if err := syncDir(filepath.Dir(path)); err != nil {
		return errors.New("could not persist quarantined renewal state")
	}
	return nil
}

func renewalAttemptDue(s snapshot, retry renewalRetry, now int64) bool {
	return renewalDeadline(s, now) && (retry.LastHead != s.Status.Head.Digest || retry.RetryAtUnix <= now)
}

func (a app) renewalStatus(status report, running bool, now int64) (report, error) {
	result := report{}
	expiry, ok := status["expires_unix"].(float64)
	if !ok {
		return nil, errors.New("missing network decision expiry")
	}
	left := int64(expiry) - now
	manager := false
	device, _ := status["device"].(string)
	if managers, ok := status["managers"].([]any); ok {
		for _, candidate := range managers {
			if id, ok := candidate.(string); ok && id == device {
				manager = true
			}
		}
	}
	var retry renewalRetry
	retryErr := os.ErrNotExist
	manager = manager && status["enrolled"] == true
	if manager && status["publication_valid"] == true && left > 0 {
		retryErr = load(a.path("automatic-renewal.json"), &retry)
		if retryErr != nil && !os.IsNotExist(retryErr) {
			return report{
				"state": "renewal_state_unreadable", "last_failure": "renewal_state_unreadable",
			}, nil
		}
	}
	switch {
	case status["publication_valid"] != true || left <= 0:
		result["state"] = "publication_expired_manual_recovery"
	case !manager:
		result["state"] = "not_a_current_manager"
	case !running:
		result["state"] = "manager_service_stopped"
	case left > int64(renewalWindow.Seconds()):
		result["state"] = "waiting_for_renewal_window"
	case retryErr == nil && retry.LastHead == currentStatusHead(status) && retry.RetryAtUnix > now:
		result["state"] = "retry_scheduled"
	case retryErr == nil && retry.Failures > 0 && retry.LastHead == currentStatusHead(status):
		result["state"] = "retry_due"
	default:
		result["state"] = "eligible_on_service_tick"
	}
	if manager && running && status["publication_valid"] == true && renewalDue(int64(expiry), now) {
		proposal, err := lock(a.path("proposal.lock"))
		if err == errBusy {
			result["state"] = "proposal_in_progress"
		} else if err != nil {
			return nil, err
		} else {
			proposal.Close()
		}
	}
	if retryErr == nil && retry.LastHead == currentStatusHead(status) {
		result["retry_at_unix"] = retry.RetryAtUnix
		result["failures"] = retry.Failures
		result["last_attempt_unix"] = retry.LastAttemptUnix
		if retry.LastFailure != "" {
			result["last_failure"] = retry.LastFailure
		}
		if retry.LastHead != "" {
			result["last_head"] = retry.LastHead
		}
	}
	return result, nil
}

func currentStatusHead(status report) string {
	head, _ := status["head"].(report)
	digest, _ := head["digest"].(string)
	return digest
}
