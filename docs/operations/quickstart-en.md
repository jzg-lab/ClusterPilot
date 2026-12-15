# ClusterPilot Node · two-device quick start

Use this guide to create an isolated test network, approve a second machine and check the connection from both ends. The network owner chooses the managers. The person at each machine runs the local installer and keeps its identity private. No existing ClusterPilot server, AI account, browser or compiler is required.

[中文指南](node-install.md) · [Release node-v0.1.0-preview.12](https://github.com/jzg-lab/ClusterPilot/releases/tag/node-v0.1.0-preview.12) · [Back to the project](../../README.md)

## 1. Install on both machines

Use Linux x86_64 or macOS on Apple Silicon. Keep both clocks in sync. Pick a private /24 that does not overlap your LAN, container or VPN networks. The second machine must be able to reach a TCP port on the first. The default mode runs without a TUN device. It does not expose a public management API or enable general access to the host.

| Output of `uname -sm` | Signed bundle |
| --- | --- |
| `Linux x86_64` | [Download for native Linux x86_64](https://github.com/jzg-lab/ClusterPilot/releases/download/node-v0.1.0-preview.12/ClusterPilot-Node-linux-amd64-12.tar.gz) · Installation crashed under x86_64 emulation on ARM. Use native hardware. |
| `Darwin arm64` | [Download for macOS](https://github.com/jzg-lab/ClusterPilot/releases/download/node-v0.1.0-preview.12/ClusterPilot-Node-darwin-arm64-12.tar.gz) · This preview has no Apple notarization. Keep system protections enabled and follow your organization's software approval process. |

Confirm the [archive hash](../../deploy/node/releases/12/SHA256SUMS) and [publisher key fingerprint](../../deploy/node/releases/12/RELEASE-PIN.txt) through a trusted channel before running anything. A checksum downloaded alongside the file only checks for transfer errors. The commands below download one package, verify its hash and install it for the current user. Run them **once on each new machine** with `curl`, `tar` and your platform's checksum utility. Start with unused `~/Pilot` and `~/Pilot-download-12` paths.

```sh
(
  set -eu
  umask 077
  base='https://github.com/jzg-lab/ClusterPilot/releases/download/node-v0.1.0-preview.12'
  case "$(uname -sm)" in
    "Linux x86_64") platform=linux-amd64; sha=6e43aa480e74f686f02d19fd31dd76739b53b4b79b3c7d418da77ebc990a89e4 ;;
    "Darwin arm64") platform=darwin-arm64; sha=72b7140438f836db70555174322054a556cecef1d551c6eb8f3ea4ab2186845d ;;
    *) echo "Unsupported platform" >&2; exit 1 ;;
  esac
  pin=9b2e60b5417f9b0378f09f9d77d6732639c7a809fc3ebde8040fe21e81751229
  file="ClusterPilot-Node-$platform-12.tar.gz"
  mkdir "$HOME/Pilot-download-12"
  cd "$HOME/Pilot-download-12"
  curl -fL --proto '=https' --proto-redir '=https' -o "$file" "$base/$file"
  if [ "$platform" = linux-amd64 ]; then
    printf '%s  %s\n' "$sha" "$file" | sha256sum -c -
  else
    printf '%s  %s\n' "$sha" "$file" | shasum -a 256 -c -
  fi
  tar -xzf "$file"
  ./clusterpilot-node/cpilot install "$HOME/Pilot" "$pin"
  "$HOME/Pilot/cpilot" doctor
)
```

Look for `"release":12`, `"state":"installed"` and `"bundle_verified":true`. Stop on any error. Keep the archive for repairs. Set `P="$HOME/Pilot/cpilot"` again whenever you open a new shell.

## 2. Create the network on the first machine

Replace `192.168.1.20:20110` with a reachable local IPv4 address and a free TCP port on the first machine. Use the same site name for machines sharing a failure domain. The example uses `home` for both.

```sh
P="$HOME/Pilot/cpilot"
"$P" create studio first home 10.213.54.1 192.168.1.20:20110 "$HOME/studio-owner"
"$P" start
"$P" status
```

Record the full `network_pin` from the first machine. It contains the network name and owner public key. Protect the owner directory separately, preferably offline. The first machine starts as manager, contact point and membership publisher. If it is your only publisher, other peers may fail to reconnect when it is offline.

## 3. Apply from the second machine

Replace uppercase placeholders with actual values. Verify `NETWORK_PIN` directly with the owner. The release key fingerprint is only for software installation.

```sh
P="$HOME/Pilot/cpilot"
"$P" join NETWORK_PIN second home 10.213.54.2
"$P" status
```

The expected state is `pending_approval`. Send only the file named by `request` (`application.json`) over a trusted channel. Read the full `fingerprint` to the manager separately. An unapproved application expires after ten minutes. Check with the manager before using `reissue`.

## 4. Review on the first machine

Replace `APPLICATION` with the received path and `FINGERPRINT` with the full fingerprint from the second machine.

```sh
"$P" inspect APPLICATION FINGERPRINT
```

Check the identity, address, generation, site and expiry. Only approve the expected device. Use a new output file.

```sh
"$P" approve APPLICATION FINGERPRINT "$HOME/studio-admission.json"
"$P" publications
```

Return `studio-admission.json` privately to the second device. Confirm the full `head` separately. After a timeout, check `status` before retrying. Never share a device directory, a private key or the owner directory.

## 5. Verify in both directions

On the second device, replace `HISTORY` with the received file path and `HEAD` with the confirmed digest.

```sh
"$P" accept HISTORY HEAD
"$P" start
"$P" verify first
```

On the first device, run `"$P" verify second`. Look for `connected`, matching membership digests and consistent paths. The `via` field identifies a direct link or a relay. If you see only `ready_local`, allow routes to settle and check `"$P" discovery` and `"$P" status` at both ends. Automatic NAT hole punching is disabled in this preview.

A successful connection grants no file, shell or project access. To test a single fixed response, run `"$P" allow-sample second 60` on the first machine, then `"$P" sample first` on the second. Compare the request IDs on both ends. Revoke with `"$P" allow-sample second 0` on the first machine and confirm the same read is denied.

## 6. Maintain or stop the trial

- Check `"$P" status` for expiry. Network publications last at most seven days. Plan to run `"$P" renew` on a manager on day five, check `"$P" publications`, and verify both directions again. Member identity expiry is separate.
- The owner can appoint several enrolled devices as managers. Three managers need two votes for changes. Two managers need both. Assigning a manager does not provision a backup publisher or relay.
- To try a future update, verify the newer archive separately and extract it in a fresh directory. On one machine at a time run `"$P" upgrade /absolute/new/clusterpilot-node`, then `doctor` and `verify`. Use `"$P" rollback` to restore the previous program version. Membership history stays in place.
- For a manual trial, run `"$P" stop` on each device when finished. `"$P" uninstall keep-state` removes local programs and keeps private state. Removal from a network requires a separate membership decision and checks on the other machines.

This pre-release is for isolated trials. Multi-host cold starts and withdrawal of established connections still need testing on independent networks. See the [test evidence](../delivery/results.md#独立节点包验收) and the [full Chinese manual](../../deploy/node/GUIDE.txt) for service registration, changing roles, replacement and recovery.

## Optional single-host check

The [smoke test on main](node-install.md#只用公开的第-12-版) uses one public archive and two disposable identities. It checks both directions and confirms a sample read is denied after withdrawal. On one Linux host the default loopback test timed out even though both nodes were ready locally. Tests in separate Linux network namespaces passed. See the [post-release results](../delivery/results.md#发布后从公开入口复验). The script is optional for normal two-device use.
