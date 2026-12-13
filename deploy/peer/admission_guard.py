"""Supervise exactly one outbound, listener-free EasyTier admission publisher.

A signer installs a signed projection in a private contact store. The signer key,
original issuer DB and business credentials are not inputs to this process.
Run a separate service group so a supervisor crash cannot orphan its child.
"""
import argparse
import ipaddress
import json
import os
from pathlib import Path
import re
import signal
import subprocess
import sys
import time


def require(value):
    if not value:
        raise ValueError("aborted admission publication")


def check(config, root, *args):
    raw = subprocess.run([config["verifier"], args[0], root, *args[1:]],
                         capture_output=True, timeout=3, check=True,
                         env={"PATH": "/usr/bin:/bin", "LANG": "C"}).stdout
    return json.loads(raw)


def validate(config):
    require(set(config) == {"core", "verifier", "network", "ip", "rpc", "relay", "port"})
    for key in ("core", "verifier"):
        path = Path(config[key])
        require(path.is_absolute() and path.is_file() and not path.stat().st_mode & 0o022)
    require(re.fullmatch(r"[A-Za-z0-9_.-]{1,128}", config["network"]))
    require(ipaddress.IPv4Address(config["ip"]).is_private and not ipaddress.IPv4Address(config["ip"]).is_loopback)
    address = ipaddress.IPv4Address(config["relay"])
    require(address.is_loopback or (address.is_global and not address.is_multicast))
    for field in ("rpc", "port"):
        require(type(config[field]) is int and 1024 <= config[field] < 65536)
    require(config["port"] != config["rpc"])


def guard(config, store, marker, secret, identity, contact="E"):
    validate(config)
    require(contact in ("E", "F"))
    require(store.is_dir() and not store.is_symlink() and not store.stat().st_mode & 0o077
            and not (store / "signer.pk8").exists())
    info = check(config, store, "render")
    require(info["contact"] == contact and info["network"] == config["network"] and info["active_members"] > 0)
    digest = info["digest"]

    def until():
        state = check(config, store, "guard", digest)
        require(state["stage"] == "guarded" and state["version"] == info["version"])
        return state["stop_unix"]

    expiry = until()
    started = time.monotonic()
    monotonic_end = started + expiry - time.time()
    require(monotonic_end > started + 1)
    # The dedicated publisher is not a target, relay or subnet gateway.
    cmd = [config["core"], "--network-name", config["network"], "--instance-name", "cp-admission-" + contact,
           "--bind-device", "false",
           "--hostname", contact, "--no-tun", "--secure-mode", "true", "--private-mode", "true",
           "--disable-upnp", "--disable-udp-hole-punching", "--disable-tcp-hole-punching",
           "--disable-ipv6", "--disable-p2p", "--stun-servers", "--stun-servers-v6",
           "--accept-dns", "false", "--disable-kcp-input", "--disable-quic-input",
           "--disable-relay-kcp", "--disable-relay-quic", "--no-listener",
           "--ipv4", config["ip"] + "/24", "--rpc-portal", f"127.0.0.1:{config['rpc']}",
           "--rpc-portal-whitelist", "127.0.0.1/32", "--console-log-level", "error",
           "--tcp-whitelist", "0", "--udp-whitelist", "0",
           "--credential-file", str(store / "members.json"),
           "--peers", f"tcp://{config['relay']}:{config['port']}"]
    require(secret and identity and not marker.is_symlink())
    env = {"PATH": "/usr/bin:/bin", "LANG": "C", "HOME": str(marker.parent),
           "ET_NETWORK_SECRET": secret, "ET_LOCAL_PRIVATE_KEY": identity}
    proc = subprocess.Popen(cmd, cwd=marker.parent, env=env, stdin=subprocess.DEVNULL,
                            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        print("guarded version", info["version"], "count", info["active_members"], "until", expiry, flush=True)
        while True:
            # Re-evaluate after suspend and after every external verification.
            remaining = min(expiry - time.time(), monotonic_end - time.monotonic())
            if remaining <= 0:
                print("lease ended", flush=True)
                return
            try:
                proc.wait(timeout=min(remaining, 1.5))
            except subprocess.TimeoutExpired:
                if time.time() >= expiry or time.monotonic() >= monotonic_end:
                    return
                require(until() == expiry)
                # Lifecycle evidence only. The CLI and a fresh target read
                # must independently confirm actual reachability.
                state = dict(version=info["version"], pid=proc.pid, observed_unix=int(time.time()),
                             stop_unix=expiry, active_members=info["active_members"])
                pending = marker.with_suffix(".pending")
                with pending.open("x") as f:
                    os.fchmod(f.fileno(), 0o600)
                    json.dump(state, f)
                pending.replace(marker)
            else:
                raise RuntimeError("publisher exited")
    finally:
        if proc.poll() is None:
            proc.terminate()
            try:
                proc.wait(timeout=2)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait()
        marker.unlink(missing_ok=True)


def install_public(config, store, contact, credentials):
    require(contact in ("E", "F"))
    signed = credentials / "current.signed"
    public = credentials / "public.key"
    if store.exists():
        # A previously expired lease may legitimately receive a newer
        # decision. Check the pin before apply, without rendering expired data.
        require(not store.is_symlink() and store.is_dir() and not (store / "signer.pk8").exists())
        trust = json.loads((store / "trust.json").read_bytes())
        require(trust == dict(network=config["network"], contact=contact, public=public.read_text().strip()))
        check(config, store, "apply", signed)
    else:
        check(config, store, "init", config["network"], contact, public, signed)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("config", type=Path)
    parser.add_argument("store", type=Path)
    parser.add_argument("runtime", type=Path)
    parser.add_argument("--provisioned", action="store_true")
    parser.add_argument("--contact", choices=("E", "F"), default="E",
                        help="locally assigned publisher role, fixed for the lifetime of this store")
    opts = parser.parse_args()
    os.umask(0o077)
    runtime = opts.runtime.resolve()
    require(not runtime.stat().st_mode & 0o077)
    # Overlapping supervisors must not start a second identity on the same RPC.
    import fcntl
    with (runtime / "publisher.lock").open("a") as lock:
        fcntl.flock(lock.fileno(), fcntl.LOCK_EX | fcntl.LOCK_NB)
        for name in ("state.pending", "state.json"):
            (runtime / name).unlink(missing_ok=True)
        config = json.loads(opts.config.read_bytes())
        validate(config)
        if opts.provisioned:
            credentials = Path(os.environ["CREDENTIALS_DIRECTORY"])
            require(os.geteuid() != 0)
            if opts.contact == "F":
                # This separate trust domain consumes its own provisioned
                # identity. No fallback to another unit's environment.
                secret = (credentials / "network").read_text().strip()
                identity = (credentials / "identity").read_text().strip()
                require(secret and identity and secret != identity)
                relay = ipaddress.IPv4Address(config["relay"])
                require(relay.is_global or (relay.is_loopback and config["network"].startswith("cp-lab-")))
            else:
                require(os.environ["ET_NETWORK_NAME"] == config["network"])
            install_public(config, opts.store, opts.contact, credentials)
        if not opts.provisioned or opts.contact == "E":
            secret = os.environ["ET_NETWORK_SECRET"]
            identity = os.environ["ET_LOCAL_PRIVATE_KEY"]
        guard(config, opts.store.resolve(), runtime / "state.json",
              secret, identity, opts.contact)


def shutdown(*_):
    raise SystemExit(0)


if __name__ == "__main__":
    signal.signal(signal.SIGTERM, shutdown)
    try:
        main()
    except (RuntimeError, ValueError, KeyError, TypeError, OSError, subprocess.SubprocessError):
        print("admission publisher stopped, verify signed state, clock and local setup", file=sys.stderr)
        raise SystemExit(1) from None
