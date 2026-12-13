import http.client
import threading
import unittest
from http.server import ThreadingHTTPServer
from unittest.mock import Mock

from server import UI


class OwnerRoutesTest(unittest.TestCase):
    def test_require_owner_and_matching_origin(self):
        with ThreadingHTTPServer(("127.0.0.1", 0), UI) as server:
            host = "127.0.0.1:" + str(server.server_port)
            server.authority, server.secret = host, "owner-test"
            server.chat = Mock()
            server.chat.history.return_value = {"turns": []}
            worker = threading.Thread(target=server.serve_forever, daemon=True)
            worker.start()
            try:
                for route in ["chat", "chat/send", "inventory"]:
                    for token, origin in [("wrong", "http://" + host), ("owner-test", "https://other.example")]:
                        self.assertEqual(self.post(host, route, token, origin), 403)
                server.chat.send.assert_not_called()
                self.assertEqual(self.post(host, "chat", "owner-test", "http://" + host), 200)
            finally:
                server.shutdown()
                worker.join()

    def post(self, host, route, token, origin):
        conn = http.client.HTTPConnection(host, timeout=2)
        try:
            conn.request("POST", "/api/" + route, "{}", {
                "Authorization": "Bearer " + token, "Origin": origin, "Content-Type": "application/json"})
            result = conn.getresponse()
            result.read()
            return result.status
        finally:
            conn.close()
