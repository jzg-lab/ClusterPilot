"""Exercise the authenticated web handler with a single temporary owner session."""
import http.client
import json
import secrets
import sys
import threading
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "ui"))
from server import UI, ThreadingHTTPServer

with ThreadingHTTPServer(("127.0.0.1", 0), UI) as server:
    server.authority = "127.0.0.1:" + str(server.server_port)
    server.secret = secrets.token_hex(32)
    threading.Thread(target=server.handle_request, daemon=True).start()
    client = http.client.HTTPConnection(server.authority, timeout=15)
    client.request("POST", "/api/hostname", '{"node":"C"}', {
        "Content-Type": "application/json",
        "Origin": "http://" + server.authority,
        "Authorization": "Bearer " + server.secret,
    })
    reply = client.getresponse()
    body = json.load(reply)
    if reply.status != 200:
        raise RuntimeError(body)
    print(json.dumps(body))
    client.close()
