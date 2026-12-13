"""Owner web conversation with the management Pi on A."""
import json
import re
import sqlite3
import subprocess
import tempfile
import threading
from contextlib import closing
from uuid import UUID

from pi_config import ConfigError


def ask_pi(directory, prompt):
    sessions = directory / "web-pi-sessions"
    sessions.mkdir(mode=0o700, exist_ok=True)
    command = ["/opt/clusterpilot/bin/clusterpilot-agent", "--print", "--mode", "json",
               "--no-prompt-templates", "--session-dir", str(sessions),
               "--session-id", "90b8ea37-e005-4ead-ab8c-ce3dddb5e950"]
    with tempfile.TemporaryFile() as events:
        subprocess.run(command, input=("网页用户说：\n" + prompt).encode(), stdout=events,
                       stderr=subprocess.DEVNULL, timeout=360, check=True)
        events.seek(0)
        answer = ""
        for line in events:
            event = json.loads(line)
            message = event.get("message", {})
            if event.get("type") == "message_end" and message.get("role") == "assistant":
                answer = ""
                if message.get("stopReason") == "stop":
                    answer = "\n".join(part["text"] for part in message["content"]
                                       if part.get("type") == "text").strip()
        if answer:
            return answer
    raise ValueError("Missing completed reply")


class Chat:
    def __init__(self, directory):
        self.directory = directory
        self.path = directory / "web-chat.sqlite3"
        with closing(sqlite3.connect(self.path)) as db, db:
            db.execute("""CREATE TABLE IF NOT EXISTS turns
                          (id TEXT PRIMARY KEY, prompt TEXT NOT NULL, state TEXT NOT NULL,
                           reply TEXT NOT NULL DEFAULT '')""")
            db.execute("UPDATE turns SET state='error', reply=? WHERE state='working'",
                       ("页面服务已重启。请先核对任务结果，再决定是否重发。",))

    def history(self):
        with closing(sqlite3.connect(self.path)) as db:
            db.row_factory = sqlite3.Row
            rows = db.execute("SELECT * FROM turns ORDER BY rowid DESC LIMIT 50").fetchall()
            return {"turns": [dict(row) for row in reversed(rows)]}

    def send(self, data):
        prompt = data.get("prompt")
        key = data.get("id")
        if not isinstance(prompt, str) or not 1 <= len(prompt.strip()) <= 3000:
            raise ConfigError("请输入 1 至 3000 个字符的任务。")
        if not isinstance(key, str) or not re.fullmatch(r"[a-f0-9-]{36}", key) or str(UUID(key)) != key:
            raise ConfigError("发送编号无效，请重新打开对话。")
        prompt = prompt.strip()
        with closing(sqlite3.connect(self.path)) as db, db:
            db.execute("BEGIN IMMEDIATE")
            existing = db.execute("SELECT prompt FROM turns WHERE id=?", (key,)).fetchone()
            if existing:
                if existing[0] != prompt:
                    raise ConfigError("发送编号已用于其他任务。")
                return
            if db.execute("SELECT 1 FROM turns WHERE state='working'").fetchone():
                raise ConfigError("Pi 正在执行上一条任务，请等回复后再发送。")
            db.execute("INSERT INTO turns (id,prompt,state) VALUES (?,?,'working')", (key, prompt))
        threading.Thread(target=self.run, args=(key, prompt), daemon=True).start()

    def run(self, key, prompt):
        try:
            reply = ask_pi(self.directory, prompt)
            state = "done"
        except (OSError, ValueError, KeyError, TypeError, subprocess.SubprocessError):
            state = "error"
            reply = "未收到 Pi 的完整回复。请检查 A 的模型连接，并核对已执行的操作后再重发。"
        with closing(sqlite3.connect(self.path)) as db, db:
            db.execute("UPDATE turns SET state=?, reply=? WHERE id=?", (state, reply, key))
