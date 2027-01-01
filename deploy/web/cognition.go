package main

import (
	"bufio"
	"bytes"
	"encoding/json"
	"io"
	"net/http"
	"os/exec"
	"sync"
	"time"
)

// A single reader keeps graph revisions and continuation cursors stable. The
// fixed executable receives one compact JSON value per line, never HTTP
// headers, the UI credential, browser identities or a caller-selected path.
type cognitionReader struct {
	mu                sync.Mutex
	args              []string
	binary, directory string
	cmd               *exec.Cmd
	input             io.WriteCloser
	output            *bufio.Scanner
}

func (c *cognitionReader) start() error {
	cmd := exec.Command(c.binary, c.args...)
	cmd.Dir, cmd.Env = c.directory, []string{}
	in, err := cmd.StdinPipe()
	if err != nil {
		return err
	}
	out, err := cmd.StdoutPipe()
	if err != nil {
		in.Close()
		return err
	}
	if err := cmd.Start(); err != nil {
		in.Close()
		out.Close()
		return err
	}
	c.cmd, c.input, c.output = cmd, in, bufio.NewScanner(out)
	c.output.Buffer(nil, 4<<20)
	return nil
}

func (c *cognitionReader) stop() {
	if c.cmd != nil {
		c.input.Close()
		_ = c.cmd.Process.Kill()
		_ = c.cmd.Wait()
		c.cmd = nil
	}
}

func (c *cognitionReader) read(line []byte) []byte {
	c.mu.Lock()
	defer c.mu.Unlock()
	if c.cmd == nil && c.start() != nil {
		return nil
	}
	process := c.cmd.Process
	timer := time.AfterFunc(5*time.Second, func() { _ = process.Kill() })
	defer timer.Stop()
	if _, err := c.input.Write(line); err == nil && c.output.Scan() && json.Valid(c.output.Bytes()) {
		return bytes.Clone(c.output.Bytes())
	}
	c.stop()
	return nil
}

func (g *gateway) serveCognition(w http.ResponseWriter, r *http.Request, login string) {
	if !g.sessions.valid(login, time.Now()) {
		reply(w, 401, "登录已到期，请重新登录。")
		return
	}
	select {
	case g.inFlight <- struct{}{}:
		defer func() { <-g.inFlight }()
	default:
		reply(w, 503, "当前请求较多，请稍后再试。")
		return
	}
	raw, err := io.ReadAll(http.MaxBytesReader(w, r.Body, 131072))
	var compact bytes.Buffer
	if err != nil || json.Compact(&compact, raw) != nil {
		reply(w, 400, "请求格式或长度无效。")
		return
	}
	compact.WriteByte('\n')
	var data []byte
	if g.fleet != nil {
		if bytes.HasPrefix(compact.Bytes(), []byte(`{"profile":`)) {
			data = g.fleet.profile(g, compact.Bytes(), login)
		} else {
			data = g.fleet.owner(g, compact.Bytes(), login)
		}
	} else if s := g.services; s != nil && s.active() {
		data = s.owner(g, compact.Bytes(), login)
		if !s.active() {
			data = nil
		}
	} else {
		data = g.cognition.read(compact.Bytes())
	}
	if !g.sessions.valid(login, time.Now()) {
		reply(w, 401, "请重新登录。")
		return
	}
	if data == nil {
		reply(w, 503, "认知网络暂时不可用，请稍后重新同步。")
		return
	}
	if (g.fleet != nil || g.pairing != nil || g.backup != nil || g.harness != nil) && bytes.Equal(bytes.TrimSpace(compact.Bytes()), []byte(`"workspace"`)) {
		var workspace map[string]json.RawMessage
		if json.Unmarshal(data, &workspace) == nil && workspace["at"] != nil {
			if g.fleet != nil && g.fleet.ready() {
				workspace["profiles"] = g.fleet.profiles.summary()
			}
			if g.pairing != nil {
				workspace["pairing"] = json.RawMessage("true")
			}
			if g.harness != nil {
				workspace["harness"] = json.RawMessage("true")
			}
			if g.backup != nil {
				workspace["backup"] = json.RawMessage("true")
			}
			data, _ = json.Marshal(workspace)
		}
	}
	w.Header().Set("Content-Type", "application/json; charset=utf-8")
	_, _ = w.Write(data)
}
