#!/usr/bin/env bash
# Offline companion to bootstrap_package.py. Run only via check_service_packages.sh --clean.
set -euo pipefail
trap 'echo "Clean bootstrap check failed at line $LINENO" >&2' ERR
[[ $EUID = 0 && -f /.dockerenv && $(cat /proc/1/comm) = systemd && $(ls /sys/class/net) = lo ]]
[[ -z $(ip route show default) && -z $(ip -6 route show default) ]]
for path in /opt/bootstrap-trial /etc/clusterpilot{,-member} /opt/clusterpilot{,-member} /var/lib/clusterpilot-*; do
  [[ ! -e $path && ! -L $path ]]
done
for account in cp-executor cp-controller; do
  useradd --system --user-group --no-create-home --shell /usr/sbin/nologin "$account"
done
base=/opt/bootstrap-trial
member=/var/lib/clusterpilot-members/trial
install -d -m 755 "$base" /run/sshd
install -d -m 2750 -o cp-executor -g cp-controller /var/lib/clusterpilot-members
cd "$base"

# Two isolated stacks. Only the test container can see these links.
ns=cp-bootstrap-control
control=(ip netns exec "$ns")
ip netns add "$ns"
ip link add test0 type veth peer name test1 netns "$ns"
ip addr add 192.0.2.2/30 dev test0
ip link set test0 up
ip -n "$ns" addr add 192.0.2.1/30 dev test1
ip -n "$ns" link set test1 up
ip -n "$ns" link set lo up
echo '10.245.77.2 trial.cp.invalid' >> /etc/hosts
network="clean-$(openssl rand -hex 8)"
umask 077
ET_NETWORK_SECRET="$(openssl rand -hex 32)" ET_LOCAL_PRIVATE_KEY="$(openssl rand -base64 32)" \
  "${control[@]}" /kit/easytier-core --network-name "$network" --hostname B \
  --secure-mode true --private-mode true --disable-upnp --disable-p2p --disable-ipv6 \
  --disable-tcp-hole-punching --disable-udp-hole-punching --stun-servers --stun-servers-v6 \
  --accept-dns false --rpc-portal 127.0.0.1:17452 --ipv4 10.245.77.1/24 \
  --listeners tcp://192.0.2.1:11010 --dev-name cplab0 --credential-file "$base/members.json" \
  >/dev/null 2>&1 &
mesh_pid=$!
for i in {1..30}; do
  kill -0 "$mesh_pid"
  if ip -n "$ns" -o addr show dev cplab0 2>/dev/null | grep -q '10.245.77.1/24'; then break; fi
  sleep 1
done
ip -n "$ns" -o addr show dev cplab0 | grep -q '10.245.77.1/24'
ssh-keygen -q -t ed25519 -N '' -f host
"${control[@]}" /kit/easytier-cli -p 127.0.0.1:17452 -o json credential generate \
  --ttl 600 --credential-id lab-C --reusable false |
  sed -n 's/.*"credential_secret":[[:space:]]*"\([^"]*\)".*/\1/p' |
  /kit/clusterpilot-prepare --directory "$base/trial" --bin-dir /kit --name trial.cp.invalid \
    --public-ip 192.0.2.2 --controller-public-ip 192.0.2.1 --controller-ip 10.245.77.1 \
    --private-ip 10.245.77.2/24 --peer-ip 192.0.2.1 --network "$network" --ssh-host-key "$base/host.pub"

id sshd >/dev/null 2>&1 || useradd --system --no-create-home --shell /usr/sbin/nologin sshd
cat > sshd_config <<CONFIG
HostKey $base/host
AuthorizedKeysFile $base/trial/authorized_key
UsePAM yes
AuthenticationMethods publickey
PasswordAuthentication no
KbdInteractiveAuthentication no
PermitRootLogin forced-commands-only
DisableForwarding yes
PidFile $base/sshd.pid
CONFIG
/usr/sbin/sshd -t -f "$base/sshd_config"
/usr/sbin/sshd -f "$base/sshd_config"

unit=clusterpilot-executor.service
executor=/etc/clusterpilot/executor
install -D -m 755 /kit/clusterpilot-executor /opt/clusterpilot/bin/clusterpilot-executor
install -m 644 /kit/"$unit" /etc/systemd/system/
install -d -m 755 /etc/systemd/system/"$unit".d /etc/clusterpilot "$executor"
cat > /etc/systemd/system/"$unit".d/trial.conf <<CONFIG
[Service]
NetworkNamespacePath=/run/netns/$ns
IPAddressAllow=192.0.2.2 10.245.77.2
CONFIG
openssl rand -hex 32 > "$executor/token"
cat > "$executor/settings.json" <<CONFIG
{"listen":"127.0.0.1:7413","agent":"management","audit_file":"/var/lib/clusterpilot-executor/audit",
"token_file":"$executor/token","bootstrap_nodes":["trial"],"targets":{"trial":$(cat trial/target.json)}}
CONFIG
chgrp cp-executor "$executor"/*
chmod 640 "$executor"/*
systemctl daemon-reload
systemctl start "$unit"
for path in trial/identity trial/bundle.tar.gz "$executor/token"; do
  if runuser -u cp-controller -- test -r "$path"; then exit 1; fi
done

# Readiness never sends a business request. Keep all synthetic tokens off argv.
wait_listener() {
  for i in {1..30}; do
    if "${control[@]}" ss -Hltn "sport = :$1" | grep -q "127.0.0.1:$1"; then return 0; fi
    sleep 1
  done
  return 1
}
local_request() {
  local code
  code=$(printf 'Authorization: Bearer %s\n' "$(<"$1")" | "${control[@]}" curl -q --noproxy '*' \
    -sS --max-time 210 -H @- -X "$2" -o reply -w '%{http_code}' "http://127.0.0.1:$3")
  [[ $code = 200 ]]
  request_id=$(sed -n 's/.*"request_id":"\([0-9a-f]*\)".*/\1/p' reply)
  [[ $request_id =~ ^[0-9a-f]{32}$ ]]
}
enroll() {
  wait_listener 7413
  local_request "$executor/token" POST 7413/v1/nodes/trial/bootstrap
  grep -qF "\"result\":\"$1\"" reply
  [[ -z $(find /opt -maxdepth 1 -name '.clusterpilot-bootstrap.*' -print -quit) ]]
}
enroll joined
grep -qF "$request_id" "$member"
echo "Clean install and private verification $request_id"
sha256sum "$member" > enrollment.sha256
mv trial/identity trial/disabled
systemctl restart "$unit"
enroll already_joined
sha256sum -c --quiet enrollment.sha256
for service in clusterpilot-member-node clusterpilot-member-mesh; do
  systemctl is-active --quiet "$service"
  systemctl is-enabled --quiet "$service"
done

# Read the new member via the normal controller identity after removing the installation key.
scope=/var/lib/clusterpilot-controller
install -d -m 700 -o cp-controller -g cp-controller "$scope"
cp trial/{node.token,tls.pem} "$scope/"
openssl rand -hex 32 > "$scope/management"
cat > "$scope/settings" <<CONFIG
{"listen":"127.0.0.1:7410","audit_file":"$scope/reads",
"agents":{"management":{"token_file":"$scope/management","nodes":["trial"]}},
"nodes":{"trial":{"endpoint":"https://trial.cp.invalid:7411","ca_file":"$scope/tls.pem",
"token_file":"$scope/node.token","private_ip":"10.245.77.2","membership_file":"$member"}}}
CONFIG
chown cp-controller:cp-controller "$scope"/*
chmod 600 "$scope"/*
"${control[@]}" runuser -u cp-controller -- /kit/clusterpilot controller "$scope/settings" &
wait_listener 7410
local_request "$scope/management" GET 7410/v1/nodes/trial/hostname
grep -qF "\"hostname\":\"$(hostname)\"" reply
for audit in "$scope/reads" /var/lib/clusterpilot-member-node/audit.jsonl; do
  [[ $(grep -cF "$request_id" "$audit") = 1 ]]
done
echo "Clean executor restart, idempotent enrollment and authorized read $request_id"
