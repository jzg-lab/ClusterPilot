#!/usr/bin/env bash
# Only for a disposable Linux VM running Docker. No public network or host state.
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ $# -lt 1 || $# -gt 2 || "$1" != /* || ! -d "$1" || -L "$1" ]]; then
  echo 'usage: bash scripts/check_service_packages.sh /absolute/candidates [--wait-for-expiry|--clean]' >&2
  exit 2
fi
stage="$1"
shift
[[ $# == 0 || "$1" == --wait-for-expiry || "$1" == --clean ]]
: "${CP_OFFLINE_TEST_IMAGE:?set to a trusted, local amd64 systemd test image in a disposable Docker VM}"
docker image inspect "$CP_OFFLINE_TEST_IMAGE" --format '{{.Architecture}}' | grep -qx amd64
python3 -B tests/rust_packages.py "$stage"
id=''
drop_test_container() {
  if [[ -n "$id" ]]; then
    docker rm -f "$id" >/dev/null
    id=''
  fi
}
trap drop_test_container EXIT
trap 'exit 130' INT TERM
new_service_lab() {
  drop_test_container
  local -a options
  options=(--privileged --cgroupns=private --security-opt label=disable)
  # Optional for a minimal test image which shares systemd with a disposable
  # guest. Never mount the developer's filesystem or a production host.
  if [[ "${CP_OFFLINE_GUEST_USR:-0}" == 1 ]]; then
    options+=(-v /usr:/usr:ro)
  fi
  id=$(docker run -d --pull=never --network none "${options[@]}" --tmpfs /run \
    --tmpfs /run/lock --tmpfs /tmp --entrypoint /lib/systemd/systemd \
    "$CP_OFFLINE_TEST_IMAGE" --unit=multi-user.target)
  docker exec "$id" sh -ec 'test -f /.dockerenv; test "$(cat /proc/1/comm)" = systemd;
    test "$(ls /sys/class/net)" = lo; test -z "$(ip route show default)"
    for i in $(seq 1 60); do
      if systemctl is-active --quiet multi-user.target 2>/dev/null; then exit 0; fi
      sleep 1
    done
    echo "systemd did not finish starting" >&2; exit 1'
}
copy_lab_file() {
  docker cp "$1" "$id:$2"
}
run_lab_command() {
  docker exec "$id" sh -ec "$1"
}
enable_service_credentials() {
  run_lab_command 'test "$(findmnt -T /run -no TARGET)" = /run
    test "$(findmnt -T /run -no FSTYPE)" = tmpfs
    if test "$(findmnt -T /run -no PROPAGATION)" = private; then mount --make-shared /run; fi'
  docker exec "$id" systemd-run --quiet --wait --collect --pipe -p DynamicUser=yes \
    -p SetCredential=probe:test /bin/sh -ec 'test -r "$CREDENTIALS_DIRECTORY/probe"'
}

new_clean_lab() {
  new_service_lab
  docker exec "$id" bash -eu -c '
    [[ -z $(ip -6 route show default) ]]
    for tool in python python3 go rustc cargo; do
      if command -v "$tool" >/dev/null; then echo "unexpected runtime $tool" >&2; exit 1; fi
    done
    [[ -z $(find /usr /opt /root -type f -executable \( -name "python[0-9]*" -o -name python -o -name go -o -name rustc -o -name cargo \) -print -quit) ]]
    echo "No Python, Go or Rust tools found in the isolated service environment"'
}

copy_bootstrap_kit() {
  copy_lab_file "$stage/bootstrap" /kit
  copy_lab_file "$stage/project/A/bin/clusterpilot" /kit/
  copy_lab_file "$stage/relay/easytier-cli" /kit/
  run_lab_command 'chmod 755 /kit; chown -R root:root /kit; cd /kit; sha256sum --quiet -c SHA256SUMS'
}

if [[ "${1:-}" == --clean ]]; then
  [[ "${CP_OFFLINE_GUEST_USR:-0}" == 0 ]] || { echo 'clean checks require a self-contained image' >&2; exit 2; }
  new_clean_lab
  copy_bootstrap_kit
  copy_lab_file tests/clean_bootstrap.sh /clean_bootstrap.sh
  docker exec "$id" bash /clean_bootstrap.sh
  new_clean_lab
  enable_service_credentials
  copy_lab_file "$stage/project" /project
  copy_lab_file "$stage/relay" /opt/clusterpilot-relay
  copy_lab_file "$stage/admission/links/standby/linux" /opt/clusterpilot-standby
  copy_lab_file tests/clean_services.sh /clean_services.sh
  digest=$(shasum -a 256 "$stage/project/SHA256SUMS" | awk '{print $1}')
  docker exec "$id" bash /clean_services.sh "$digest"
  drop_test_container
  exit 0
fi

new_service_lab
copy_lab_file "$stage/relay" /opt/clusterpilot-relay
copy_lab_file tests/relay_package.py /relay_package.py
run_lab_command 'chown -R root:root /opt/clusterpilot-relay; chmod 755 /opt/clusterpilot-relay; python3 -B /relay_package.py'

new_service_lab
copy_lab_file "$stage/relay" /opt/clusterpilot-relay
copy_lab_file "$stage/admission/links/standby/linux" /opt/clusterpilot-standby
for old in deploy/peer/{release,standby_peer}.py; do copy_lab_file "$old" /opt/clusterpilot-standby/; done
for driver in tests/{standby,relay}_package.py; do copy_lab_file "$driver" /; done
run_lab_command 'chown -R root:root /opt/clusterpilot-relay /opt/clusterpilot-standby;
  chmod 755 /opt/clusterpilot-relay; chmod 700 /opt/clusterpilot-standby;
  cp /opt/clusterpilot-relay/easytier-cli /opt/clusterpilot-standby/; python3 -B /standby_package.py'

new_service_lab
copy_bootstrap_kit
for driver in tests/{bootstrap_package,easytier_lab,easytier_linux_lab,local_tls}.py; do
  copy_lab_file "$driver" /kit/
done
run_lab_command 'python3 -B /kit/bootstrap_package.py'

new_service_lab
enable_service_credentials
copy_lab_file "$stage/project" /project
copy_lab_file tests/project_package.py /project_package.py
digest=$(shasum -a 256 "$stage/project/SHA256SUMS" | awk '{print $1}')
run_lab_command 'chown -R root:root /project; chmod 700 /project'
docker exec "$id" python3 -B /project_package.py /project "$digest" "$@"
drop_test_container
echo 'Offline relay, standby, bootstrap and project service checks passed.'
