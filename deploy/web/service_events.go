package main

import (
	"errors"
	"net"
	"os"
	"os/user"
	"path/filepath"
	"regexp"
	"strconv"
	"strings"
	"time"
)

// Separate write-only signal for trusted local deployment tools. Do not
// share the login control socket, session credentials, or web request path.
const eventSocket = "/run/clusterpilot-service-events/notify.sock"

var eventID = regexp.MustCompile("^[a-f0-9]{32}$")
var eventName = regexp.MustCompile("^[A-Za-z0-9_-]{1,64}$")

func validChange(node, profile, kind, id string) bool {
	return eventName.MatchString(node) && eventName.MatchString(profile) &&
		(kind == "installed" || kind == "deployed" || kind == "removed") && eventID.MatchString(id)
}
func sendChange(path, node, profile, kind, id string) error {
	if !validChange(node, profile, kind, id) {
		return errors.New("expected service-changed NODE PROFILE installed|deployed|removed REQUEST_ID")
	}
	c, err := net.DialUnix("unixgram", nil, &net.UnixAddr{Name: path, Net: "unixgram"})
	if err != nil {
		return err
	}
	defer c.Close()
	if err = c.SetWriteDeadline(time.Now().Add(time.Second)); err != nil {
		return err
	}
	_, err = c.Write([]byte(strings.Join([]string{node, profile, kind, id}, " ")))
	return err
}
func (s *serviceInventory) listenChanges(path string) error {
	if info, err := os.Lstat(path); err == nil {
		if info.Mode()&os.ModeSocket == 0 {
			return errors.New("invalid event socket path")
		}
		if err = os.Remove(path); err != nil {
			return err
		}
	} else if !os.IsNotExist(err) {
		return err
	}
	c, err := net.ListenUnixgram("unixgram", &net.UnixAddr{Name: path, Net: "unixgram"})
	if err != nil {
		return err
	}
	if path == eventSocket {
		if err = allowChangeWriters(path); err != nil {
			c.Close()
			return err
		}
	}
	if err = os.Chmod(path, 0620); err != nil {
		c.Close()
		return err
	}
	if err = c.SetReadDeadline(time.Unix(s.until, 0)); err != nil {
		c.Close()
		return err
	}
	go func() {
		defer c.Close()
		var b [192]byte
		for {
			n, _, err := c.ReadFromUnix(b[:])
			if err != nil {
				return
			}
			if n >= len(b) {
				continue
			}
			fields := strings.Split(string(b[:n]), " ")
			if len(fields) == 4 && validChange(fields[0], fields[1], fields[2], fields[3]) {
				s.changed(fields[0], fields[1], fields[3], time.Now().Unix())
			}
		}
	}()
	return nil
}

// Only this separate runtime directory is traversable by the notification
// group. The owner's private control and state directories stay at 0700.
func allowChangeWriters(path string) error {
	group, err := user.LookupGroup("clusterpilot-changes")
	if err != nil {
		return err
	}
	id, err := strconv.Atoi(group.Gid)
	if err != nil {
		return err
	}
	if err = os.Chown(path, -1, id); err != nil {
		return err
	}
	dir := filepath.Dir(path)
	if err = os.Chown(dir, -1, id); err != nil {
		return err
	}
	return os.Chmod(dir, 0710)
}
