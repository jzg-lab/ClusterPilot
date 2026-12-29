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
            self.assertNotIn("private-channel", str(command))
            self.assertEqual(command[command.index("--system-prompt") + 1], "你是 ClusterPilot 的资源管理员。")
            self.assertEqual(json.loads(input), {"prompt": prompt, "selection": selection, "pairing": False})
            self.assertEqual(kwargs["env"]["CLUSTERPILOT_WEB_CHAT"], "1")
            self.assertEqual(kwargs["env"]["CLUSTERPILOT_WEB_SERVICES"], "private-channel")
            for block in [[{"type": "thinking", "thinking": "private"}],
                          [{"type": "text", "text": "已完成"}]]:
                msg = {"role": "assistant", "stopReason": "stop", "content": block}
                stdout.write(json.dumps({"type": "message_end", "message": msg}).encode() + b"\n")
        with tempfile.TemporaryDirectory() as tmp, patch("subprocess.run", side_effect=fake_run) as run:
            for prompt, selection in [("@/etc/example", None), ("--help\n然后呢？", "土耳其 D\n选错了")]:
                self.assertEqual(ask_pi(Path(tmp), prompt, selection, services="private-channel"), "已完成")
            self.assertEqual(run.call_args_list[0].args, run.call_args_list[1].args)

    def test_duplicate_concurrent_failure_and_restart(self):
        with tempfile.TemporaryDirectory() as tmp, patch("pi_chat.threading.Thread") as worker:
            chat = Chat(Path(tmp))
            data = {"prompt": "查 B", "id": str(uuid4())}
            chat.send(data)
            chat.send(data)
            with self.assertRaises(ConfigError):
                chat.send(dict(data, selection="C"))
            for invalid in [123, "D" * 3000]:
                with self.assertRaises(ConfigError):
                    chat.send(dict(data, selection=invalid))
            worker.assert_called_once()
            with self.assertRaises(ConfigError):
                chat.send(dict(data, id=str(uuid4())))
            with patch("pi_chat.ask_pi", side_effect=subprocess.TimeoutExpired("pi", 1)):
                chat.run(data["id"], data["prompt"])
            self.assertEqual(chat.history()["turns"][0]["state"], "error")
            chat.send(dict(data, id=str(uuid4())))
            self.assertEqual(Chat(Path(tmp)).history()["turns"][-1]["state"], "error")
