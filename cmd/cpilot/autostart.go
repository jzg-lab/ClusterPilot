package main

import (
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"regexp"
	"runtime"
)

// Only generate a service definition. Registration, removal and the choice
// of service account remain local, explicit operating system operations.
var servicePath = regexp.MustCompile(`^/[a-zA-Z0-9/_. -]+$`)

func (a app) definition(platform string, uid int) (string, string, error) {
	if !servicePath.MatchString(a.root) || filepath.Clean(a.root) != a.root || uid < 0 {
		return "", "", errors.New("service path must be absolute and contain only letters, digits, spaces, dots, slashes, underscores and hyphens")
	}
	program := a.path("cpilot")
	label := "org.clusterpilot.node." + sha([]byte(program))[:12]
	switch platform {
	case "linux":
		return label + ".service", fmt.Sprintf(`[Unit]
Description=ClusterPilot private network node
After=network-online.target
Wants=network-online.target

[Service]
Type=simple
User=%d
UMask=0077
NoNewPrivileges=yes
ExecStart="%s" run
KillMode=control-group
Restart=on-failure
RestartSec=5
TimeoutStopSec=35

[Install]
WantedBy=multi-user.target
`, uid, program), nil
	case "darwin":
		if uid == 0 {
			return "", "", errors.New("a LaunchAgent requires a login user")
		}
		return label + ".plist", fmt.Sprintf(`<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>%s</string>
  <key>ProgramArguments</key><array><string>%s</string><string>run</string></array>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><dict><key>SuccessfulExit</key><false/></dict>
  <key>ThrottleInterval</key><integer>10</integer>
  <key>ProcessType</key><string>Background</string>
</dict>
</plist>
`, label, program), nil
	default:
		return "", "", errors.New("unsupported operating system")
	}
}

func (a app) serviceFile(path string) (report, error) {
	cfg, err := a.config()
	if err != nil {
		return nil, err
	}
	if _, err = a.snapshot(cfg); err != nil {
		return nil, err
	}
	name, body, err := a.definition(runtime.GOOS, os.Geteuid())
	if err != nil {
		return nil, err
	}
	if err = publish(path, []byte(body)); err != nil {
		return nil, err
	}
	return report{"state": "generated", "file": path, "service_name": name, "registered": false}, nil
}
