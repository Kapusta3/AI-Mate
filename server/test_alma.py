import base64
import os
from pathlib import Path
import secrets
import tempfile
import unittest
from unittest.mock import patch

import alma


class GatewayTests(unittest.TestCase):
    def test_basic_auth(self):
        value = "пример:с двоеточием"
        token = base64.b64encode(("alma:" + value).encode()).decode()
        self.assertEqual(alma.password_from_header("Basic " + token), value)
        for header in ("", "Basic %%%", "Basic /w==", "Bearer " + token, "Basic " + "x" * 400):
            self.assertEqual(alma.password_from_header(header), "")

    def test_password_change(self):
        with tempfile.TemporaryDirectory() as directory, patch.dict(
                os.environ, CREDENTIALS_DIRECTORY=directory):
            password = secrets.token_urlsafe(24)
            path = Path(directory, "password")
            for value in (password, secrets.token_urlsafe(24)):
                salt = secrets.token_bytes(16)
                path.write_bytes(salt + alma.derive(value, salt))
                self.assertTrue(alma.verify(value))
                self.assertFalse(alma.verify(""))
            self.assertFalse(alma.verify(password))

    def test_thread_isolation(self):
        for web in (True, False):
            chat = alma.Chat(web)
            chat.request({"method": "initialize", "id": 1})
            chat.request({"method": "initialized"})
            start = chat.request({"method": "thread/start", "id": 2, "params": {
                "model": "other", "cwd": "/tmp", "sandbox": "other", "config": {}}})
            self.assertEqual(start["params"]["model"], "gpt-6-astra")
            self.assertTrue(start["params"]["ephemeral"])
            self.assertEqual(start["params"]["sandbox"], "read-only")
            self.assertNotIn("cwd", start["params"])
            self.assertEqual(start["params"]["config"]["web_search"], "live" if web else "disabled")
            chat.thread = "current"
            for method in ("account/read", "command/exec", "thread/resume", "turn/start"):
                with self.assertRaises(ValueError):
                    chat.request({"method": method, "id": 3, "params": {"threadId": "other"}})
            with self.assertRaises(ValueError):
                chat.request({"method": "turn/start", "id": 4, "params": {
                    "threadId": "current", "input": [{"type": "localImage", "path": "file"}]}})
            allowed = chat.request({"method": "turn/start", "id": 5, "params": {
                "threadId": "current", "input": [{"type": "text", "text": "test"}], "model": "other"}})
            self.assertNotIn("model", allowed["params"])


if __name__ == "__main__":
    unittest.main()
