//go:build linux

package main

import (
	"os/exec"
	"syscall"
)

// The supervisor owns both local services and its background proposer.
// They must not outlive the membership guard or the local proposal lock.
func bindChildLifetime(cmd *exec.Cmd) {
	if cmd.SysProcAttr == nil {
		cmd.SysProcAttr = &syscall.SysProcAttr{}
	}
	cmd.SysProcAttr.Pdeathsig = syscall.SIGKILL
}
