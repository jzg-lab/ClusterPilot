#!/usr/bin/env bash
# Test driver for a fresh, offline systemd container. No real credentials or host service access.
set -euo pipefail
trap 'echo "Clean service check failed at line $LINENO" >&2' ERR
[[ $EUID = 0 && -f /.dockerenv && $(cat /proc/1/comm) = systemd && $(ls /sys/class/net) = lo ]]
[[ -z $(ip route show default) && -z $(ip -6 route show default) ]]
for item in /etc/clusterpilot /opt/clusterpilot{,-project,-web} /var/lib/clusterpilot-{web,agent}; do
  [[ ! -e $item && ! -L $item ]]
done
chown -R root:root /project /opt/clusterpilot-{relay,standby}
chmod 700 /project /opt/clusterpilot-standby
chmod 755 /opt/clusterpilot-relay

# Synthetic input. Only the container owns these addresses and it has no outbound routes.
relay=/opt/clusterpilot-relay/clusterpilot-relay-maintenance
standby=/opt/clusterpilot-standby/clusterpilot-standby
cp /opt/clusterpilot-relay/easytier-cli /opt/clusterpilot-standby/
network="cp-isolated-$(openssl rand -hex 6)"
ip addr add 1.1.1.1/32 dev lo
SSH_CONNECTION="9.9.9.9 35000 1.1.1.1 22" "$relay" prepare <<JSON
{"network":"$network","local":"1.1.1.1","origins":{"A":"9.9.9.9","B":"208.67.222.222","C":"8.8.8.8","Mac":"9.9.9.9"}}
JSON
"$relay" activate
"$relay" verify
"$relay" confirm
systemctl restart clusterpilot-relay
"$relay" verify
ip addr add 9.9.9.9/32 dev lo
ip addr add 8.8.8.8/32 dev lo
ip route replace local 1.1.1.1/32 dev lo src 9.9.9.9 table local
export ET_NETWORK_SECRET="$(openssl rand -hex 32)"
start_local_peer() {
  local name=$1 address=$2 rpc=$3
  shift 3
  ET_LOCAL_PRIVATE_KEY="$(openssl rand -base64 32)" /opt/clusterpilot-relay/easytier-core \
    --instance-name "$name" --hostname "$name" --ipv4 "$address/24" \
    --network-name "$network" --secure-mode true --private-mode true --no-tun \
    --disable-p2p --disable-upnp --disable-ipv6 --disable-tcp-hole-punching \
    --disable-udp-hole-punching --stun-servers --stun-servers-v6 --accept-dns false \
    --rpc-portal "127.0.0.1:$rpc" "$@" >/dev/null 2>&1 &
  peer_pid=$!
}
start_local_peer B 10.74.55.2 17453 --listeners tcp://8.8.8.8:11010
primary_pid=$peer_pid
start_local_peer C 10.74.55.3 17458 --no-listener --peers tcp://8.8.8.8:11010
member_pid=$peer_pid
unset ET_NETWORK_SECRET
for i in {1..30}; do
  kill -0 "$primary_pid" "$member_pid"
  if /opt/clusterpilot-standby/easytier-cli -p 127.0.0.1:17458 -o json connector list 2>/dev/null | grep -q '8.8.8.8:11010'; then break; fi
  sleep 1
done
"$standby" C prepare <<<'{"role":"C","primary":"8.8.8.8","relay":"1.1.1.1"}'
"$standby" C attach
for i in {1..30}; do
  result=$("$standby" C verify)
  if [[ $result = *'"original_up":1'* && $result = *'"relay_seen":true'* && $result = *'"transport_up":true'* ]]; then break; fi
  sleep 1
done
"$standby" C confirm
systemctl restart clusterpilot-standby
result=$("$standby" C verify)
[[ $result = *'"original_up":1'* && $result = *'"relay_seen":true'* && $result = *'"transport_up":true'* ]]
"$standby" C rollback
result=$("$standby" C verify)
[[ $result = *'"original_up":1'* && $result = *'"configured":false'* ]]
kill "$primary_pid" "$member_pid"
"$relay" rollback
[[ ! -e /etc/systemd/system/clusterpilot-relay.service && -z $(ss -Hltn 'sport = :21776') ]]
if nft list table inet cp_standby_d >/dev/null 2>&1; then exit 1; fi
echo 'Clean relay and standby install, confirmation, restart and removal passed'

# Prepare two local releases. Only static test assets change.
for account in cp-agent cp-controller; do
  useradd --system --user-group --no-create-home --shell /usr/sbin/nologin "$account"
done
install -d -o cp-agent -g cp-agent -m 700 /var/lib/clusterpilot-agent
install -d -m 755 /etc/clusterpilot/controller
cd /etc/clusterpilot
umask 077
for name in agent inventory ui; do
  openssl rand -hex 32 > "$name.token"
  chgrp cp-agent "$name.token"
  chmod 640 "$name.token"
  if [[ $name != ui ]]; then
    install -g cp-controller -m 640 "$name.token" "controller/$name.token"
  fi
done
printf 'CP_WEB_BIND=127.0.0.1\n' > web-bind.conf
cat > controller/settings.json <<'JSON'
{"listen":"127.0.0.1:7410","audit_file":"/var/lib/clusterpilot-controller/audit.jsonl","agents":{"management":{"token_file":"/etc/clusterpilot/controller/agent.token"}},"inventory_token_file":"/etc/clusterpilot/controller/inventory.token"}
JSON
chgrp cp-controller controller/settings.json
chmod 640 controller/settings.json
umask 022
cp -a /project /next
for file in /next/A/ui/index.html /next/web/public/index.html; do
  echo '<!-- clean service test -->' >> "$file"
done
for part in /next/A /next/web /next; do
  (cd "$part"; find . -type f ! -path ./SHA256SUMS -print0 | LC_ALL=C sort -z | xargs -0 sha256sum > SHA256SUMS)
done
current=/opt/clusterpilot-project/current
tool=clusterpilot-project-maintenance
release=/opt/clusterpilot-project/releases
first=$1
second=$(sha256sum /next/SHA256SUMS | cut -d' ' -f1)
[[ $first != "$second" ]]
/project/"$tool" stage "$first"
/next/"$tool" stage "$second"
check_project_release() {
  local version=$1
  [[ $(readlink -f "$current") = "$release/$version" ]]
  "$release/$version/$tool" verify
  for unit in clusterpilot-controller clusterpilot-ui clusterpilot-web; do
    systemctl is-active --quiet "$unit"
    pid=$(systemctl show -p MainPID --value "$unit")
    [[ $(readlink -f "/proc/$pid/exe") = "$release/$version/"* ]]
  done
  curl -fsS --noproxy '*' --max-time 10 http://127.0.0.1:7412/ | cmp - "$current/A/ui/index.html"
  [[ $(curl -sS --noproxy '*' --max-time 10 -o /dev/null -w '%{http_code}' http://127.0.0.1:7410/v1/nodes) = 401 ]]
}
"$release/$first/$tool" activate
check_project_release "$first"
"$release/$first/$tool" confirm
sha256sum /var/lib/clusterpilot-web/owner.json /etc/clusterpilot/*.token > /run/identity.sha256
systemctl restart clusterpilot-controller clusterpilot-ui clusterpilot-web
check_project_release "$first"
"$release/$second/$tool" activate
check_project_release "$second"
"$release/$second/$tool" confirm
"$release/$second/$tool" rollback
check_project_release "$first"
sha256sum -c --quiet /run/identity.sha256
echo 'Clean controller, UI and gateway installation, restart, upgrade and rollback passed'
