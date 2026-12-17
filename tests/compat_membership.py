"""Cross-check Go and Rust v1 membership signatures with a disposable key."""
import base64
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]
GO_DIR = ROOT / "deploy/web"


def run(args, **kwargs):
    return subprocess.run(args, check=True, timeout=20, stdin=subprocess.DEVNULL,
                          capture_output=True, text=True, **kwargs)


def main():
    binary = Path(sys.argv[1] if len(sys.argv) > 1 else os.environ.get(
        "CP_MEMBERSHIP", ROOT / "node-rs/target/release/clusterpilot-membership"))
    if not binary.is_absolute():
        binary = (ROOT / binary).resolve()
    with tempfile.TemporaryDirectory(prefix="cp-membership-compat-") as raw:
        root = Path(raw)
        root.chmod(0o700)
        emitted = root / "go.signed"
        go_check = ["go", "test", "-count=1", "-run", "^TestRustMembershipCompatibility$", "./internal/admission"]
        env = {k: v for k, v in os.environ.items() if k not in ("CP_TEST_EMIT_GO", "CP_TEST_VERIFY_RUST")}
        run(go_check, cwd=GO_DIR, env={**env, "CP_TEST_EMIT_GO": str(emitted)})
        verifier = root / "verifier"
        run([str(binary), "init", str(verifier), "cp-compat-network", "compat-contact",
             str(emitted) + ".pin", str(emitted)])
        accepted = list(verifier.glob("*.signed"))
        if len(accepted) != 1:
            raise AssertionError("expected one verified Go membership")
        run([str(binary), "check", str(verifier)])
        signer = root / "signer"
        run([str(binary), "keygen", str(signer), "cp-compat-network"])
        now = int(time.time())
        policy = {
            "network": "cp-compat-network", "version": 1, "issued_unix": now - 1,
            "expires_unix": now + 600,
            "members": [{
                "id": "compat-member", "pubkey": base64.b64encode(bytes(range(1, 33))).decode(),
                "created_at_unix": now - 10, "expiry_unix": now + 700,
            }],
        }
        source = root / "policy.json"
        source.write_text(json.dumps(policy, separators=(",", ":")))
        source.chmod(0o600)
        run([str(binary), "sign", str(signer), str(source)])
        records = list(signer.glob("*.signed"))
        if len(records) != 1:
            raise AssertionError("expected one signed Rust membership")
        rust_record = root / "rust.signed"
        rust_record.write_bytes(records[0].read_bytes())
        pin = (signer / "public.key").read_text().strip()
        (root / "rust.signed.pin").write_text(pin)
        (root / "rust.signed.pin").chmod(0o600)
        run(go_check, cwd=GO_DIR, env={**env, "CP_TEST_VERIFY_RUST": str(rust_record)})
        print("Go -> Rust and Rust -> Go v1 membership signatures passed")


if __name__ == "__main__":
    main()
