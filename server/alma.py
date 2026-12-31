#!/usr/bin/python3 -I
"""Alma AI HTTPS and WebSocket gateway. One ephemeral Codex thread per authenticated chat."""
import asyncio as aio
import base64
import collections
import getpass
import hashlib
import hmac
import json
import os
from pathlib import Path
import secrets
import ssl
import subprocess
import sys
import tempfile
import time

CONFIG = Path("/etc/alma-ai")
MODEL = "gpt-6-astra"
CODEX = "/usr/local/bin/alma-codex"
LIMIT = 32 * 1024 * 1024
attempts = collections.deque()
checks = aio.Semaphore(2)
slots = aio.Semaphore(8)


def derive(password, salt):
    return hashlib.scrypt(password.encode(), salt=salt, n=32768, r=8, p=3, maxmem=67108864)


def change_password():
    if os.geteuid() != 0:
        sys.exit("Run sudo alma-passwd")
    if sys.stdin.isatty():
        password = getpass.getpass("Новый пароль Alma AI: ")
        if password != getpass.getpass("Повторите пароль: "):
            sys.exit("Пароли не совпадают.")
    else:
        password = sys.stdin.readline().rstrip("\r\n")
    if len(password) < 16 or len(password.encode()) > 256:
        sys.exit("Нужно от 16 символов до 256 байт.")
    salt = secrets.token_bytes(16)
    record = salt + derive(password, salt)
    with tempfile.NamedTemporaryFile(dir=CONFIG, delete=False) as f:
        f.write(record)
    os.replace(f.name, CONFIG / "password")
    subprocess.run(["systemctl", "restart", "alma-ai.service"], check=True)
    print("Пароль Alma AI обновлён. Предыдущие сеансы закрыты.")


def verify(password):
    record = (Path(os.environ["CREDENTIALS_DIRECTORY"]) / "password").read_bytes()
    return (len(record) == 80 and isinstance(password, str)
            and 16 <= len(password) <= 256
            and hmac.compare_digest(record[16:], derive(password, record[:16])))


def encode(value):
    return json.dumps(value, ensure_ascii=False, separators=(",", ":"), allow_nan=False).encode() + b"\n"


async def send(writer, value):
    writer.write(encode(value))
    await aio.wait_for(writer.drain(), 30)


class Chat:
    def __init__(self, web):
        self.web = web
        self.stage = "initialize"
        self.thread = None
        self.pending = set()
        self.thread_request = None
        self.init_request = None

    def request(self, msg):
        # Never pass client-supplied config, paths, command requests or account RPCs.
        method, ident, p = msg.get("method"), msg.get("id"), msg.get("params", {})
        if method is None and ident in self.pending:
            self.pending.remove(ident)
            result = msg["result"]
            return {"id": ident, "result": {"success": result["success"],
                                            "contentItems": result["contentItems"]}}
        if method != self.stage or (method != "initialized" and type(ident) is not int):
            raise ValueError()
        if method == "initialize":
            self.init_request = ident
            self.stage = "initialized"
            args = {"clientInfo": {"name": "ai_mate", "version": "1.0.0"},
                    "capabilities": {"experimentalApi": True}}
        elif method == "initialized":
            self.stage = "thread/start"
            return {"method": method}
        elif method == "thread/start":
            self.stage = "turn/start"
            self.thread_request = ident
            args = {"ephemeral": True, "sandbox": "read-only", "approvalPolicy": "never",
                    "modelProvider": "openai", "model": MODEL,
                    "developerInstructions": p.get("developerInstructions", ""),
                    "config": {"web_search": "live" if self.web else "disabled", "mcp_servers": {},
                               "features": {"shell_tool": False, "apps": False, "plugins": False}}}
            if p.get("dynamicTools"):
                args["dynamicTools"] = [{"type": "function", "name": t["name"],
                                         "description": t["description"], "inputSchema": t["inputSchema"]}
                                        for t in p["dynamicTools"]]
        elif method == "turn/start" and self.thread and p["threadId"] == self.thread:
            items = []
            for item in p["input"]:
                if item["type"] == "text":
                    items.append({"type": "text", "text": item["text"]})
                elif item["type"] == "image" and item["url"].startswith("data:image/"):
                    items.append({"type": "image", "url": item["url"]})
                else:
                    raise ValueError()
            args = {"threadId": self.thread, "input": items}
            for k in ("effort", "summary"):
                if k in p:
                    args[k] = p[k]
        else:
            raise ValueError()
        return {"method": method, "id": ident, "params": args}

    async def receive(self, ws, proc):
        async for message in ws:
            line = message.data
            await send(proc.stdin, self.request(json.loads(line)))

    async def reply(self, proc, ws):
        while line := await proc.stdout.readline():
            msg = json.loads(line)
            method = msg.get("method")
            if method == "item/tool/call":
                self.pending.add(msg["id"])
            elif method and "id" in msg:
                await send(proc.stdin, {"id": msg["id"], "error": {"code": -32601, "message": "Unsupported"}})
                continue
            elif method and not method.startswith(("item/", "turn/", "thread/tokenUsage/", "error", "warning")):
                continue
            elif not method and self.init_request is not None and msg.get("id") == self.init_request:
                self.init_request = None
                if "result" in msg:
                    msg["result"] = {}
            elif not method and self.thread_request is not None and msg.get("id") == self.thread_request and "result" in msg:
                self.thread = msg["result"]["thread"]["id"]
                msg["result"] = {"thread": {"id": self.thread}, "model": msg["result"]["model"]}
                self.thread_request = None
            await aio.wait_for(ws.send_str(encode(msg).decode()), 30)


async def run(ws, action):
    if action == "models":
        args = ["debug", "models"]
    else:
        args = ["app-server", "--listen", "stdio://", "--disable", "shell_tool", "--disable",
                "apps", "--disable", "plugins", "--forced-login-method", "chatgpt",
                "-c", 'web_search="live"' if action == "web" else 'web_search="disabled"', "-c", "mcp_servers={}"]
    proc = await aio.create_subprocess_exec(CODEX, *args, stdin=aio.subprocess.PIPE,
                                            stdout=aio.subprocess.PIPE, stderr=aio.subprocess.DEVNULL, limit=LIMIT)
    tasks = set()
    try:
        if action == "models":
            raw, _ = await aio.wait_for(proc.communicate(), 15)
            models = [{"slug": MODEL, "visibility": "list",
                       "supported_reasoning_levels": [{"effort": item["effort"]}
                                                       for item in m.get("supported_reasoning_levels", [])]}
                      for m in json.loads(raw)["models"] if m["slug"] == MODEL and m["visibility"] == "list"]
            return {"models": models}
        chat = Chat(action == "web")
        tasks = {aio.create_task(chat.receive(ws, proc)), aio.create_task(chat.reply(proc, ws))}
        await aio.wait(tasks, return_when=aio.FIRST_COMPLETED)
    finally:
        for task in tasks:
            task.cancel()
        await aio.gather(*tasks, return_exceptions=True)
        if proc.returncode is None:
            proc.kill()
        await proc.wait()


def password_from_header(header):
    scheme, _, data = header.partition(" ")
    if scheme.lower() != "basic" or len(data) > 360:
        return ""
    try:
        user, _, password = base64.b64decode(data, validate=True).decode().partition(":")
        return password if user == "alma" else ""
    except ValueError:
        return ""


async def handle(request):
    from aiohttp import web
    ip = request.remote
    now = time.monotonic()
    while attempts and attempts[0][0] < now - 60:
        attempts.popleft()
    if len(attempts) >= 60 or sum(a[1] == ip for a in attempts) >= 8 or slots.locked():
        raise web.HTTPTooManyRequests()
    attempt = (now, ip)
    attempts.append(attempt)
    password = password_from_header(request.headers.get("Authorization", ""))
    async with aio.timeout(8):
        async with checks:
            ok = await aio.to_thread(verify, password)
    del password
    if not ok:
        raise web.HTTPUnauthorized(headers={"WWW-Authenticate": 'Basic realm="Alma AI", charset="UTF-8"'})
    attempts.remove(attempt)
    if slots.locked():
        raise web.HTTPTooManyRequests()
    async with slots:
        action = request.path.rsplit("/", 1)[1]
        if action == "models":
            return web.json_response(await run(None, action), headers={"Cache-Control": "no-store"})
        ws = web.WebSocketResponse(compress=False, max_msg_size=LIMIT, receive_timeout=1800)
        await ws.prepare(request)
        try:
            await run(ws, action)
        finally:
            await ws.close()
        return ws


def application():
    from aiohttp import web
    app = web.Application(client_max_size=2048)
    for endpoint in ("models", "chat", "web"):
        app.router.add_get("/v1/" + endpoint, handle, allow_head=False)
    return app


def main():
    from aiohttp import web
    cfg = Path(os.environ["CREDENTIALS_DIRECTORY"])
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.minimum_version = ssl.TLSVersion.TLSv1_3
    context.set_alpn_protocols(["http/1.1"])
    context.load_cert_chain(cfg / "tls.crt", cfg / "tls.key")
    web.run_app(application(), host="0.0.0.0", port=443, ssl_context=context,
                access_log=None, print=None, shutdown_timeout=2)


if __name__ == "__main__":
    if Path(sys.argv[0]).name == "alma-passwd":
        change_password()
    else:
        main()
