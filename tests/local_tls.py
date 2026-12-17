"""Create a short-lived test CA and a correctly constrained TLS server cert."""

from pathlib import Path
import subprocess


def make_identity(directory: Path, hostname: str) -> tuple[Path, Path, Path]:
    directory.mkdir(parents=True, exist_ok=True)
    ca_key = directory / "test-ca.key"
    ca_cert = directory / "test-ca.pem"
    server_key = directory / "test.key"
    server_csr = directory / "test.csr"
    server_cert = directory / "test.pem"
    extensions = directory / "test-server.ext"

    subprocess.run(
        [
            "openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "1",
            "-subj", "/CN=ClusterPilot disposable test CA",
            "-addext", "basicConstraints=critical,CA:TRUE",
            "-addext", "keyUsage=critical,keyCertSign,cRLSign",
            "-addext", "subjectKeyIdentifier=hash",
            "-keyout", ca_key.name, "-out", ca_cert.name,
        ],
        cwd=directory,
        capture_output=True,
        check=True,
    )
    subprocess.run(
        [
            "openssl", "req", "-new", "-newkey", "rsa:2048", "-nodes",
            "-subj", "/CN=" + hostname,
            "-keyout", server_key.name, "-out", server_csr.name,
        ],
        cwd=directory,
        capture_output=True,
        check=True,
    )
    extensions.write_text(
        "\n".join(
            (
                "basicConstraints=critical,CA:FALSE",
                "keyUsage=critical,digitalSignature,keyEncipherment",
                "extendedKeyUsage=serverAuth",
                "subjectAltName=DNS:" + hostname,
                "subjectKeyIdentifier=hash",
                "authorityKeyIdentifier=keyid,issuer",
                "",
            )
        ),
        encoding="ascii",
    )
    subprocess.run(
        [
            "openssl", "x509", "-req", "-in", server_csr.name,
            "-CA", ca_cert.name, "-CAkey", ca_key.name, "-set_serial", "1",
            "-days", "1", "-extfile", extensions.name, "-out", server_cert.name,
        ],
        cwd=directory,
        capture_output=True,
        check=True,
    )
    return server_cert, server_key, ca_cert
