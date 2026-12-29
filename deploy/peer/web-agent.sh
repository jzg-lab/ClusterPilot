#!/bin/sh
# Bound only inside the owner UI service. The installed CLI and guest keep their tools.
set -eu
export PATH=/opt/clusterpilot/runtime/bin:/usr/sbin:/usr/bin:/bin
test "$(id -un)" = cp-agent
test "${CLUSTERPILOT_WEB_CHAT:-}" = 1
export PI_CODING_AGENT_DIR=/var/lib/clusterpilot-agent CLUSTERPILOT_AGENT_TOKEN_FILE=/etc/clusterpilot/agent.token
cd /
exec /opt/clusterpilot/pi/node_modules/.bin/pi --no-extensions --no-mcp --no-tools --no-skills --no-context-files \
  --tools clusterpilot_nodes,clusterpilot_hostname,clusterpilot_resources,clusterpilot_candidates,clusterpilot_projects,clusterpilot_revision,clusterpilot_bootstrap,clusterpilot_device_overview,clusterpilot_list_services,clusterpilot_action_status,clusterpilot_inspect_device,clusterpilot_read_capacity,clusterpilot_assign_project \
  -e /opt/clusterpilot/agent/clusterpilot.ts "$@"
