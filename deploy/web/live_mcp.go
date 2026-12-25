package main

import (
	"bytes"
	"context"
	"encoding/json"
	"io"
	"net/http"
	"time"
)

type liveAttempt struct {
	ID           json.RawMessage
	Action, Node string
	Expires      int64
}

// A live call never borrows the owner's browser session. Rust consumes one
// grant before dispatch; the target still verifies its own existing rules.
func (g *gateway) liveCall(ctx context.Context, digest string, a liveAttempt) []byte {
	f := g.fleet
	member := f.byNode[a.Node]
	if member == nil || !f.ready() {
		return nil
	}
	ctx, cancel := context.WithDeadline(ctx, time.Unix(a.Expires, 0))
	defer cancel()
	allowed := func() bool {
		if ctx.Err() != nil || !f.ready() {
			return false
		}
		ping, _ := json.Marshal(map[string]any{"mcp_digest": digest, "request": map[string]any{"jsonrpc": "2.0", "id": 1, "method": "ping"}})
		var proof struct {
			JSONRPC string
			Result  json.RawMessage
		}
		return json.Unmarshal(f.reader.read(append(ping, '\n')), &proof) == nil && proof.JSONRPC == "2.0" && proof.Result != nil
	}
	result := map[string]any{"node": a.Node, "error": "未核实现场结果。本次机会已使用，请核对记录，不要重复执行。"}
	var receipt string
	outcome := "unconfirmed"
	switch a.Action {
	case "read_capacity":
		if allowed() {
			if row := g.readCapacity(ctx, a.Node); row != nil {
				result = row
				receipt = row["request_id"].(string)
				outcome = "ok"
			}
		}
	case "inspect_device":
		if member.peer != nil && member.active() && member.collecting.TryLock() {
			defer member.collecting.Unlock()
			raw := member.peer.fetch(min(member.until, a.Expires), func() bool { return member.active() && allowed() })
			if raw != nil && member.active() && allowed() {
				data := member.exchange("receipt", raw)
				member.finish("assistant", data, time.Now().Unix())
				var got struct {
					Task              string
					Complete, Changed bool
					Observed          int64
				}
				if json.Unmarshal(data, &got) == nil && eventID.MatchString(got.Task) && got.Observed > 0 && member.active() {
					receipt = got.Task
					outcome = "ok"
					if !got.Complete {
						outcome = "partial"
					}
					result = map[string]any{"node": a.Node, "request_id": receipt, "complete": got.Complete, "changed": got.Changed, "observed": got.Observed}
				}
			}
		}
	default:
		return nil
	}
	if !f.ready() {
		return nil
	}
	confirm, _ := json.Marshal(map[string]any{"mcp_completion": map[string]any{"digest": digest, "receipt": receipt, "outcome": outcome}})
	var recorded struct{ Recorded bool }
	if json.Unmarshal(f.reader.read(append(confirm, '\n')), &recorded) != nil || !recorded.Recorded {
		return nil
	}
	raw, _ := json.Marshal(result)
	body, _ := json.Marshal(map[string]any{"jsonrpc": "2.0", "id": a.ID, "result": map[string]any{"isError": receipt == "", "content": []any{map[string]any{"type": "text", "text": string(raw)}}}})
	return body
}

func (g *gateway) readCapacity(ctx context.Context, node string) map[string]any {
	payload, _ := json.Marshal(map[string]string{"node": node})
	req, err := http.NewRequestWithContext(ctx, "POST", g.backend+"/api/resources", bytes.NewReader(payload))
	if err != nil {
		return nil
	}
	req.Header.Set("Content-Type", "application/json")
	req.Header.Set("Origin", g.backend)
	req.Header.Set("Authorization", "Bearer "+g.secret)
	start := time.Now()
	res, err := g.client.Do(req)
	if err != nil {
		return nil
	}
	defer res.Body.Close()
	if res.StatusCode != 200 {
		return nil
	}
	var r struct {
		Node, Source, Agent, Action, Error, Result string
		ID                                         string    `json:"request_id"`
		At                                         time.Time `json:"sampled_at"`
		Resources                                  struct {
			OS        string  `json:"os"`
			Arch      string  `json:"arch"`
			CPU       uint32  `json:"cpu_threads"`
			Memory    uint64  `json:"memory_total_bytes"`
			Available *uint64 `json:"memory_available_bytes"`
			Disk      uint64  `json:"disk_total_bytes"`
			Free      *uint64 `json:"disk_available_bytes"`
		}
	}
	raw, e := io.ReadAll(io.LimitReader(res.Body, 16385))
	c := &r.Resources
	if e != nil || len(raw) > 16384 || json.Unmarshal(raw, &r) != nil || !eventID.MatchString(r.ID) || r.Node != node ||
		r.Error != "" || r.Result != "" && r.Result != "ok" || r.Source != "" && r.Source != "A" || r.Agent != "" && r.Agent != "management" ||
		r.Action != "" && r.Action != "resources" || r.At.Before(start.Add(-10*time.Second)) || r.At.After(time.Now().Add(10*time.Second)) ||
		c.Memory == 0 || c.Disk == 0 || c.Available == nil || *c.Available > c.Memory || c.Free == nil || *c.Free > c.Disk || c.CPU == 0 ||
		!eventName.MatchString(c.OS) || !eventName.MatchString(c.Arch) {
		return nil
	}
	return map[string]any{"node": r.Node, "sampled_at": r.At, "request_id": r.ID, "resources": c}
}
