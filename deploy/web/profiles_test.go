package main

import (
	"encoding/json"
	"fmt"
	"os"
	"strings"
	"testing"
	"time"
)

func TestProfileFields(t *testing.T) {
	for _, bad := range []map[string]string{
		{"到期日期": "2027-02-29"}, {"到期日期": "2027-01-01", "购买日期": "2027-01-02"},
		{"续费金额": "-1", "计费周期": "月", "币种": "USD"}, {"币种": "USD"}, {"续费金额": "33"},
		{"自动续费": "可能"}, {" ": "test"}, {"备注": strings.Repeat("x", 501)},
	} {
		if validFields(bad) {
			t.Fatal(bad)
		}
	}
	if !validFields(map[string]string{"到期日期": "2028-02-29", "续费金额": "12.30", "计费周期": "年", "币种": "USD"}) {
		t.Fatal("valid renewal")
	}
}

func TestProfiles(t *testing.T) {
	if os.Getenv("CP_FLEET_BROWSER") != "1" {
		t.Skip("requires clusterpilot-services")
	}
	g := newGateway("", "")
	testFleet(t, g)
	now := time.Now()
	login, err := g.sessions.exchange(g.sessions.issue(now), "local", false, signIn{}, now)
	if err != nil {
		t.Fatal(err)
	}
	f := g.fleet
	var w struct{ At json.RawMessage }
	json.Unmarshal(f.exchangeOwner([]byte(`"workspace"`)), &w)
	q := profileRequest{ID: 31, At: w.At, Source: "手动登记", Fields: map[string]string{"到期日期": "2028-02-29", "供应商": "示例云"}}
	call := func(login, expect string) {
		raw, _ := json.Marshal(q)
		v := string(f.profile(g, []byte(fmt.Sprintf(`{"profile":%s}`, raw)), login))
		if !strings.Contains(v, expect) {
			t.Fatalf("want %s, got %s", expect, v)
		}
	}
	call("", "")
	if _, err := os.Stat(f.profiles.path); !os.IsNotExist(err) {
		t.Fatal("unauthorized write")
	}
	call(login, `"version":1`)
	call(login, "stale")
	q.Version = 1
	q.Fields["供应商"] = "乙"
	call(login, `"version":2`)
	f.reader.stop()
	q.Fields = nil
	call(login, "示例云")
	call(login, "乙")
	if s := string(f.profiles.summary()); !strings.Contains(s, "2028-02-29") || strings.Contains(s, "供应商") {
		t.Fatal(s)
	}
	q.ID = 1
	call(login, `"history":null`)
	q.ID = 9999999
	call(login, "stale")
	q.ID = 31
	q.At = json.RawMessage(`{}`)
	call(login, "stale")
	if err := os.Remove(f.readyFile); err != nil {
		t.Fatal(err)
	}
	call(login, "denied")
}
