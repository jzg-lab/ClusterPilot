import json
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch
from uuid import uuid4

from pi_chat import Chat, ConfigError, ask_pi


class ChatTest(unittest.TestCase):
    def test_resume_input_and_filter_output(self):
        def fake_run(command, *, input, stdout, **kwargs):
            self.assertNotIn(prompt, command)
            self.assertTrue(input.decode().endswith(prompt))
            for block in [[{"type": "thinking", "thinking": "private"}],
                          [{"type": "text", "text": "已完成"}]]:
                msg = {"role": "assistant", "stopReason": "stop", "content": block}
                stdout.write(json.dumps({"type": "message_end", "message": msg}).encode() + b"\n")
        with tempfile.TemporaryDirectory() as tmp, patch("subprocess.run", side_effect=fake_run) as run:
            for prompt in ["@/etc/example", "--help\n然后呢？"]:
                self.assertEqual(ask_pi(Path(tmp), prompt), "已完成")
            self.assertEqual(run.call_args_list[0].args, run.call_args_list[1].args)

    def test_duplicate_concurrent_failure_and_restart(self):
        with tempfile.TemporaryDirectory() as tmp, patch("pi_chat.threading.Thread") as worker:
            chat = Chat(Path(tmp))
            data = {"prompt": "查 B", "id": str(uuid4())}
            chat.send(data)
            chat.send(data)
            worker.assert_called_once()
            with self.assertRaises(ConfigError):
                chat.send(dict(data, id=str(uuid4())))
            with patch("pi_chat.ask_pi", side_effect=subprocess.TimeoutExpired("pi", 1)):
                chat.run(data["id"], data["prompt"])
            self.assertEqual(chat.history()["turns"][0]["state"], "error")
            chat.send(dict(data, id=str(uuid4())))
            self.assertEqual(Chat(Path(tmp)).history()["turns"][-1]["state"], "error")
