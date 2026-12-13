"""Read exactly one disposable Sample project over a named trial channel."""
import http.client
import ipaddress
import json
import re
import secrets
import socket
import ssl
import time

from retained_path import BeforeRequest


def sample(host, port, project, key, pem):
    addr = ipaddress.IPv4Address(host)
    if (not addr.is_private or addr.is_unspecified or addr.is_multicast or addr.is_link_local
            or addr.is_reserved or not re.fullmatch(r"Sample[0-9a-f]{12}", project)):
        raise ValueError("expected the private trial fixture")
    ctx = ssl.create_default_context(cadata=pem)
    rid = secrets.token_hex(16)
    start = time.monotonic()
    try:
        raw = socket.create_connection((str(addr), port), timeout=7)
    except (ConnectionError, socket.timeout) as exc:
        raise BeforeRequest("connection not ready") from exc
    with raw:
        try:
            wrapped = ctx.wrap_socket(raw, server_hostname="fixture.invalid")
        except (ConnectionError, socket.timeout) as exc:
            raise BeforeRequest("transport handshake not ready") from exc
        with wrapped as tls:
            channel = http.client.HTTPSConnection("fixture.invalid", timeout=7, context=ctx)
            channel.sock = tls
            try:
                channel.request("GET", "/v1/projects/" + project + "/revision", headers={
                    "Authorization": "Bearer " + key, "X-Request-ID": rid,
                    "X-ClusterPilot-Deadline-Ms": str(round(time.time() * 1000) + 7000)})
                reply = channel.getresponse()
                body = json.loads(reply.read(4096))
                if reply.getheader("Cache-Control") != "no-store" or body["request_id"] != rid:
                    raise ValueError("trial correlation failed")
                return dict(id=rid, reply=body, status=reply.status, elapsed_ms=round(1000 * (time.monotonic() - start)))
            finally:
                channel.close()
