package main

import "testing"

func TestScopedDefault(t *testing.T) {
	for data, want := range map[string]bool{"interface: en1": true, "   interface: en11": false, "interface: en2": false, "interface: utun4": false, "": false} {
		if scopedDefault("en1", []byte(data)) != want {
			t.Error("wrong scope")
		}
	}
}
