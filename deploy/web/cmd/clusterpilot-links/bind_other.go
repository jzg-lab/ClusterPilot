//go:build !darwin

package main

import (
	"context"
	"net"
)

func dialPhysical(context.Context, string) (net.Conn, error) { return nil, unavailable }
