//go:build linux

package main

import (
	"bufio"
	"fmt"
	"os"
	"os/exec"
	"strconv"
	"strings"
	"testing"
	"time"
)

func TestChildLifetimeIsBoundToSupervisor(t *testing.T) {
	const helper = "CPILOT_CHILD_LIFETIME_HELPER"
	if os.Getenv(helper) == "1" {
		child := exec.Command("/bin/sleep", "30")
		bindChildLifetime(child)
		if err := child.Start(); err != nil {
			t.Fatal(err)
		}
		_, _ = fmt.Fprintf(os.Stdout, "%d\n", child.Process.Pid)
		select {}
	}

	supervisor := exec.Command(os.Args[0], "-test.run=^TestChildLifetimeIsBoundToSupervisor$")
	supervisor.Env = append(os.Environ(), helper+"=1")
	stdout, err := supervisor.StdoutPipe()
	if err != nil {
		t.Fatal(err)
	}
	if err = supervisor.Start(); err != nil {
		t.Fatal(err)
	}
	reaped := false
	defer func() {
		if !reaped {
			_ = supervisor.Process.Kill()
			_ = supervisor.Wait()
		}
	}()
	line, err := bufio.NewReader(stdout).ReadString('\n')
	if err != nil {
		t.Fatalf("supervisor did not report its child: %v", err)
	}
	child, err := strconv.Atoi(strings.TrimSpace(line))
	if err != nil || child <= 0 {
		t.Fatalf("invalid child PID %q", line)
	}
	if err = supervisor.Process.Kill(); err != nil {
		t.Fatal(err)
	}
	_ = supervisor.Wait()
	reaped = true

	deadline := time.Now().Add(3 * time.Second)
	for time.Now().Before(deadline) {
		stat, readErr := os.ReadFile(fmt.Sprintf("/proc/%d/stat", child))
		if os.IsNotExist(readErr) {
			return
		}
		if readErr == nil {
			rest := stat[strings.LastIndex(string(stat), ")")+1:]
			fields := strings.Fields(string(rest))
			if len(fields) > 0 && (fields[0] == "Z" || fields[0] == "X") {
				return
			}
		}
		time.Sleep(10 * time.Millisecond)
	}
	t.Fatalf("child %d survived supervisor death", child)
}
