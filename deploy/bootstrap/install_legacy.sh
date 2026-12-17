#!/bin/sh
# Run only from the administrator-approved bundle on a systemd Linux node.
set -eu
umask 077
base=/opt/clusterpilot-member
cfg=/etc/clusterpilot-member
state=/var/lib/clusterpilot-bootstrap
install -d -m 0700 "$state"
exec 9>"$state/install.lock"
flock -x 9
if [ -f "$state/installed" ]; then
  test "$(cat "$state/installed")" = "$1"
  systemctl start clusterpilot-member-mesh clusterpilot-member-node
  exit 0
fi
test -c /dev/net/tun
test "$(uname -m)" = x86_64
for tool in nft systemctl ip getent useradd; do command -v "$tool" >/dev/null; done
if [ ! -f "$state/started" ]; then
  for path in "$base" "$cfg" /etc/systemd/system/clusterpilot-member-mesh.service /etc/systemd/system/clusterpilot-member-node.service; do test ! -e "$path"; done
  ! ip link show cp-et0 >/dev/null 2>&1 || exit 1
  ! nft list table inet clusterpilot_member >/dev/null 2>&1 || exit 1
  printf '%s\n' "$1" >"$state/started"
fi
test "$(cat "$state/started")" = "$1"
if ! getent passwd cp-member-node >/dev/null; then useradd --system --user-group --no-create-home --shell /usr/sbin/nologin cp-member-node; fi
install -d -m 0755 "$base"
install -d -m 0750 -g cp-member-node "$cfg"
install -m 0755 easytier-core clusterpilot-node "$base"
install -m 0600 mesh.toml filter.nft credential.env "$cfg"
install -m 0640 -g cp-member-node settings.json node.token tls.key tls.pem "$cfg"
install -m 0644 clusterpilot-member-*.service /etc/systemd/system/
systemctl daemon-reload
systemctl enable --now clusterpilot-member-mesh.service
systemctl enable --now clusterpilot-member-node.service
# Confirm the listener actually bound after the mesh acquired its address.
for attempt in $(seq 1 40); do
  if ss -Hltn 'sport = :7411' | grep -Fq "$2:7411"; then
    printf '%s\n' "$1" >"$state/installed.next"
    mv "$state/installed.next" "$state/installed"
    exit 0
  fi
  sleep 1
done
exit 1
