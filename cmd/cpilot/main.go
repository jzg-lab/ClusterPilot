package main

import (
	"encoding/json"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"syscall"
)

const help = `ClusterPilot Node · offline operator
  cpilot install ABSOLUTE_DIRECTORY RELEASE_KEY_SHA256
  cpilot create NETWORK NAME SITE IP CONTACT_IP:PORT ABSOLUTE_OWNER_DIRECTORY [port=N] [tun]
  cpilot join NETWORK@OWNER_PUBLIC NAME SITE IP [port=N] [tun] [generation=N]
  cpilot reissue
  cpilot inspect APPLICATION FINGERPRINT
  cpilot approve APPLICATION FINGERPRINT NEW_HISTORY_FILE
  cpilot accept HISTORY HEAD
  cpilot export NEW_HISTORY_FILE
  cpilot import HISTORY HEAD
  cpilot start | run | stop | restart | status | doctor
  cpilot service-file NEW_FILE
  cpilot listener LOCAL_IP:PORT | listener off
  cpilot verify PEER | confirm PEER | probe PEER | discovery | publications | sync | recover
  cpilot allow-sample PEER SECONDS | sample PEER | sample-status
  cpilot managers OWNER_DIRECTORY ID... | publishers OWNER_DIRECTORY ID...
  cpilot provision-publisher HEAD < PROTECTED_INPUT
  cpilot contacts JSON_FILE | move ID NEW_IP | adopt-address HEAD | retire ID | renew
  cpilot retirement ID GENERATION
  cpilot retirement-receipt NEW_FILE | confirm-retirement ID GENERATION FILE
  cpilot upgrade BUNDLE | repair BUNDLE | rollback | uninstall keep-state
See GUIDE.txt for verification, pairing and rollback. Never submit host passwords.`

func execute(args []string) (report, error) {
	exe, err := os.Executable()
	if err != nil {
		return nil, err
	}
	exe, err = filepath.EvalSymlinks(exe)
	if err != nil {
		return nil, err
	}
	dir := filepath.Dir(exe)
	action, params := args[0], args[1:]
	n := len(params)
	switch {
	case action == "install" && n == 2:
		return install(dir, params[0], params[1])
	case action == "signing-key" && n == 1:
		return generateSigningKey(params[0])
	case action == "sign-release" && n == 4:
		return signRelease(params[0], params[1], params[2], params[3])
	}
	a := app{filepath.Dir(filepath.Dir(dir)), dir}
	info, err := a.metadata()
	if err != nil {
		return nil, errors.New("use the installed cpilot executable, or see --help")
	}
	if info.Removed {
		return nil, errors.New("uninstalled, restore the same verified package first")
	}
	switch {
	case (action == "upgrade" || action == "repair") && n == 1:
		return a.maintenance(action, params[0])
	case action == "rollback" && n == 0:
		return a.maintenance(action, "")
	case action == "uninstall" && n == 1 && params[0] == "keep-state":
		return a.maintenance(action, "")
	}
	if action != "run" {
		lockFile, err := lock(a.path("admin.lock"))
		if err != nil {
			return nil, err
		}
		defer lockFile.Close()
		if changesMembership(action) {
			proposal, err := lock(a.path("proposal.lock"))
			if err != nil {
				return nil, err
			}
			defer proposal.Close()
		}
		info, err = a.metadata()
		if err != nil || info.Removed {
			return nil, errors.New("installation changed, check active release")
		}
		if err = a.recoverLink(info); err != nil {
			return nil, err
		}
		if info.Active != filepath.Base(a.bin) {
			return nil, errors.New("recovered interrupted release switch, retry with the active executable")
		}
	}
	m, err := a.check(info.Pin)
	if err != nil {
		return nil, err
	}
	if action == "run" && n == 0 {
		if dest, e := os.Readlink(a.path("current")); e != nil || dest != filepath.Join("releases", filepath.Base(dir)) {
			return nil, errors.New("run only the active release")
		}
		return nil, a.run(info)
	}
	var r report
	switch {
	case action == "create" && n >= 6:
		r, err = a.initialize(params, true)
	case action == "join" && n >= 4:
		r, err = a.initialize(params, false)
	case action == "reissue" && n == 0:
		r, err = a.issueRequest(a.path("device"))
	case action == "approve" && n == 3:
		r, err = a.admit(params)
	case action == "inspect" && n == 2:
		r, err = a.engine(a.netdir(), "pair-inspect", params...)
	case action == "adopt-address" && n == 1:
		r, err = a.adoptAddress(params[0])
	case action == "provision-publisher" && n == 1:
		if info, e := os.Stdin.Stat(); e != nil || info.Mode()&os.ModeCharDevice != 0 {
			return nil, errors.New("use a dedicated private input stream")
		}
		r, err = a.provision(params[0], os.Stdin)
	case action == "export" && n == 1:
		r, err = a.export(params[0])
	case action == "retirement-receipt" && n == 1:
		var data []byte
		data, err = a.call(a.netdir(), action)
		if err == nil {
			err = publish(params[0], data)
		}
		if err == nil {
			r = report{"state": "receipt_exported", "revocation_proven": false}
		}
	case action == "confirm-retirement" && n == 3:
		r, err = a.engine(a.netdir(), action, params...)
	case action == "accept" && n == 2:
		r, err = a.engine(a.netdir(), "pair-accept", params[0], params[1], a.path("device", "application.json"))
	case action == "import" && n == 2:
		if _, err = a.engine(a.netdir(), "status"); err == nil {
			r, err = a.engine(a.netdir(), "install", params...)
		}
	case action == "status" && n == 0:
		return a.status(m)
	case action == "sample-status" && n == 0:
		return a.sampleStatus()
	case action == "service-file" && n == 1:
		r, err = a.serviceFile(params[0])
	case action == "listener" && n == 1:
		r, err = a.listener(params[0])
	case action == "doctor" && n == 0:
		if err = a.selfTest(); err != nil {
			return nil, err
		}
		r, err = a.status(m)
		if err == nil {
			r["bundle_verified"] = true
		}
	case (action == "start" || action == "stop" || action == "restart") && n == 0:
		if action != "start" {
			err = a.stop()
		}
		if err == nil && action != "stop" {
			err = a.start()
		}
		if err == nil {
			r, err = a.status(m)
			if err == nil && action != "stop" && r["state"] != "ready_local" {
				err = errors.New("node readiness changed, inspect status")
			}
		}
	case (action == "confirm" || action == "probe" || action == "verify" || action == "sample") && n == 1,
		(action == "sync" || action == "recover" || action == "publications" || action == "discovery") && n == 0,
		(action == "allow-sample" || action == "retirement") && n == 2:
		if action != "allow-sample" && action != "recover" && action != "retirement" {
			if _, err = a.config(); err != nil {
				return nil, err
			}
		}
		r, err = a.engine(a.netdir(), action, params...)
	case (action == "managers" || action == "publishers") && n >= 2,
		(action == "contacts" || action == "retire") && n == 1,
		action == "move" && n == 2,
		action == "renew" && n == 0:
		r, err = a.change(action, params)
	default:
		return nil, errors.New("unknown operation or argument count, see --help")
	}
	fields := report{"ok": err == nil}
	for _, k := range []string{"state", "outcome", "device", "incarnation", "request_id", "version", "at_unix", "allowed", "decided", "approved_by", "retirement_delivery"} {
		if value, ok := r[k]; ok {
			fields[k] = value
		}
	}
	if r["fingerprint"] != nil {
		fields["request"] = r["fingerprint"]
	}
	if e := a.audit(action, fields); e != nil && err == nil {
		return nil, errors.New("operation may have completed, audit unavailable, inspect status")
	}
	return r, err
}

func changesMembership(action string) bool {
	switch action {
	case "approve", "accept", "import", "sync", "recover", "managers", "publishers", "contacts", "move", "retire", "renew":
		return true
	}
	return false
}

func main() {
	syscall.Umask(0077)
	if len(os.Args) < 2 || os.Args[1] == "--help" || os.Args[1] == "help" {
		fmt.Println(help)
		return
	}
	if os.Args[1] == "--version" {
		fmt.Println("ClusterPilot Node API 1")
		return
	}
	r, err := execute(os.Args[1:])
	if err != nil {
		fmt.Fprintln(os.Stderr, "cpilot:", err)
		os.Exit(1)
	}
	if r != nil && json.NewEncoder(os.Stdout).Encode(r) != nil {
		os.Exit(1)
	}
}
