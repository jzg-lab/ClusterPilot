#!/usr/bin/env bash
set -euo pipefail
exec "${CLUSTERPILOT_ZIG:-zig}" ar "$@"
