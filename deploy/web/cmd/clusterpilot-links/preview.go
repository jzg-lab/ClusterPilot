package main

import (
	"clusterpilot/web/mesh"
	"io"
	"net"
	"os"
	"path/filepath"
	"time"
)

// Only an explicit local invocation may collect an observation. Neither the
// ordinary reporter nor the gateway can choose a socket or submit a task.
func previewInventory(root, binding string, out *mesh.Inventory) bool {
	if !filepath.IsAbs(root) || filepath.Clean(root) != root {
		return false
	}
	info, err := os.Lstat(root)
	if err != nil || !info.IsDir() || info.Mode().Perm()&0077 != 0 {
		return false
	}
	path := filepath.Join(root, "inventory.sock")
	fi, err := os.Lstat(path)
	if err != nil || fi.Mode()&os.ModeSocket == 0 || fi.Mode().Perm()&0077 != 0 {
		return false
	}
	start := time.Now()
	conn, err := net.DialTimeout("unix", path, time.Second)
	if err != nil {
		return false
	}
	defer conn.Close()
	if conn.SetReadDeadline(start.Add(6*time.Second)) != nil {
		return false
	}
	raw, err := io.ReadAll(io.LimitReader(conn, 7900))
	return err == nil && len(raw) < 7900 && mesh.Decode(raw, out) == nil &&
		out.Catalog == binding && out.Observed >= start.UnixMilli() &&
		out.FreeSlots <= 1 && (out.FreeSlots == 0 || (!out.Draining && len(out.Accepted)+len(out.Unsettled) == 0))
}
