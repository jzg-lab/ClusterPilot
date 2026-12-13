"""Prove a fixed offline page survives departure of both its origin and active relay."""

import base64
import hashlib
import json
import os
import secrets
import ssl
import subprocess
import time

from easytier_lab import LocalTLS, ROOT, check, stop, wait_for


class Preview:
    def __init__(self, lab, binary):
        self.lab = lab
        self.key = secrets.token_hex(16)
        self.submit = secrets.token_hex(32)
        self.review = secrets.token_hex(32)
        self.executable = binary.read_bytes()
        check(
            0 < len(self.executable) < 8 * 1024 * 1024 and self.executable.startswith(b"\x7fELF"),
            "expected a bounded Linux preview test executable",
        )
        path = lab.directory / "input.json"
        self.revision = subprocess.check_output(
            ["node", "ui/build.mjs", "--prepare", path], cwd=ROOT, text=True, timeout=30
        ).strip()
        self.manifest = path.read_bytes()
        check(hashlib.sha256(self.manifest).hexdigest() == self.revision, "bad input digest")
        from preview_job import reference_preview
        self.local = reference_preview(lab.directory)

    def configure(self, role):
        if role == "B":
            return dict(task=self.key, review=self.review)
        # Operator-provided test files travel only on authenticated SSH stdin.
        # The EasyTier service can receive only a fixed task ID and a digest.
        return dict(
            task=self.key,
            review=self.review,
            submit=self.submit,
            revision=self.revision,
            manifest=base64.b64encode(self.manifest).decode(),
            executable=base64.b64encode(self.executable).decode(),
            checksum=hashlib.sha256(self.executable).hexdigest(),
        )

    def start(self, issuer, already_connected=False, keep_connected=False, via="D"):
        lab = self.lab
        if not already_connected:
            lab.start("Mac", ["D"], credential=issuer.credentials["Mac"])

        def joined():
            return any(p["ipv4"] == lab.ip["C"] and p["cost"] == "relay(2)" for p in lab.ask("Mac", "peer"))

        lab.wait_for_forward("Mac", via, "trial-c.invalid", lab.directory / "trial.pem", 40)
        ctx = ssl.create_default_context(cafile=str(lab.directory / "trial.pem"))

        deadline = str(int(time.time()*1000)+115_000)

        def submit(status):
            request = secrets.token_hex(16)
            conn = LocalTLS("trial-c.invalid", lab.forward, context=ctx, timeout=14)
            try:
                conn.request(
                    "POST",
                    "/v1/preview/" + self.key,
                    headers={
                        "Authorization": "Bearer " + self.submit,
                        "X-Preview-Revision": self.revision,
                        "X-ClusterPilot-Deadline-Ms": deadline,
                        "X-Request-ID": request,
                    },
                )
                response = conn.getresponse()
                value = json.loads(response.read())
                check(
                    response.status == status
                    and value.get("request_id") == request
                    and response.getheader("X-Request-ID") == request,
                    "submit status mismatch",
                )
                return request, value["receipt"]
            finally:
                conn.close()

        self.request, receipt = submit(202)
        self.repeat, duplicate = submit(200)
        check(
            receipt["task_id"] == self.key
            and receipt["accepted_request_id"] == self.request
            and receipt["state"] == "accepted"
            and duplicate["accepted_request_id"] == self.request
            and receipt["deadline_ms"] == duplicate["deadline_ms"] == int(deadline)
            and duplicate["state"] in ("accepted", "running"),
            "duplicate submission",
        )
        check(joined(), "origin route changed")
        if not keep_connected:
            stop(lab.procs["Mac"])
        print(
            "preview",
            self.key,
            "accepted",
            self.request,
            "repeat",
            self.repeat,
            "at",
            receipt["accepted_ms"],
            "source retained" if keep_connected else "source stopped",
            int(time.time() * 1000),
            flush=True,
        )

    def recover(self, b):
        check(
            b.call("recover")
            == dict(task=self.key, accepted=self.request, sha256=hashlib.sha256(self.local).hexdigest()),
            "independent archive mismatch",
        )
        print("B read the archived receipt and artifact from disk after C and E exited", self.key, flush=True)

    def finish(self, b, c, on_backup):
        check(on_backup(), "missing backup route")
        active = b.call("progress")
        check(
            active["receipt"]["state"] == "running"
            and active["receipt"]["accepted_request_id"] == self.request,
            "not running after departure",
        )
        released = c.call("release")
        check(released["running"], "timing gate unavailable")

        def completed():
            result = b.call("progress")
            return result if result["receipt"]["state"] == "done" else None

        done = wait_for("remote assembly", completed, 20)
        receipt = done["receipt"]
        download = b.call("download", 40)
        artifact = base64.b64decode(download["payload"], validate=True)
        check(on_backup(), "route changed during download")
        check(
            receipt["source"] == "Mac"
            and receipt["agent"] == "build"
            and receipt["task_id"] == self.key
            and receipt["accepted_request_id"] == self.request
            and receipt["revision"] == self.revision
            and receipt["size"] == len(artifact)
            and receipt["finished_ms"] >= released["at"]
            and hashlib.sha256(artifact).hexdigest() == receipt["sha256"]
            and artifact == self.local,
            "remote artifact mismatch",
        )
        audit = c.call("evidence")
        ids = {r["request_id"]: r for r in audit["entries"]}
        check(
            audit["receipts"] == 1
            and len(ids) == len(audit["entries"])
            and sum(r["result"] == "admission_checked" for r in ids.values()) == 1
            and ids[self.request]["result"] == "admission_checked"
            and ids[self.repeat]["result"] == "existing"
            and ids[self.request]["source"] == "Mac"
            and ids[download["request"]]["result"] == "downloaded"
            and all(
                ids[req]["source"] == "B" and ids[req]["agent"] == "review"
                for req in (active["request"], done["request"], download["request"])
            ),
            "bad task audit",
        )
        if os.getenv("CP_PREVIEW_OUT"):
            with open(os.environ["CP_PREVIEW_OUT"], "xb") as out:
                out.write(artifact)
        print(
            "preview done",
            receipt["finished_ms"],
            "bytes",
            len(artifact),
            "sha256",
            receipt["sha256"],
            "download",
            download["request"],
            "receipts",
            audit["receipts"],
            "audit",
            len(ids),
            flush=True,
        )
