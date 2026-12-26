"""Local API client for AI Mate. Python 3.8+, standard library."""
import argparse
import copy
import json
import logging
import math
import os
import socket
import sys
import time
from dataclasses import dataclass, field
from pathlib import Path


class Client:
    def __init__(self, session=None):
        path = Path(session or os.environ.get("AI_MATE_SESSION", ".ai-mate-session.json"))
        self._conn = None
        self._stream = None
        self.session = json.loads(path.read_text(encoding="utf-8"))

    def __enter__(self):
        self._conn = self._connect()
        self._stream = self._conn.makefile("rb")
        return self

    def __exit__(self, *exc):
        self._stream.close()
        self._conn.close()
        self._stream = self._conn = None

    def _connect(self):
        return socket.create_connection(("127.0.0.1", self.session["port"]), timeout=16)

    def call(self, method, **params):
        request = dict(v=1, token=self.session["token"], method=method, params=params)
        if self._conn is None:
            with self:
                return self.call(method, **params)
        self._conn.sendall(json.dumps(request, allow_nan=False).encode() + b"\n")
        line = self._stream.readline()
        if not line:
            raise ConnectionError("AI Mate закрыл соединение")
        response = json.loads(line)
        if response["error"] is not None:
            raise RuntimeError(response["error"])
        return response["result"]

    def events(self, after=0):
        return self.call("events", after=after)

    def tint(self, object_id, rgba):
        return self.call("effect.tint", id=object_id, rgba=rgba)

    def play(self, object_id, clip, *, once=False, fade=0):
        return self.call("animation.play", id=object_id, clip=clip, once=once, fade=fade)

    def objects(self, kind=None):
        return [Object(self, data) for data in self.call("scene.get")["objects"]
                if kind is None or data["type"] == kind]

    def edit(self, operation, *, revision=None):
        return self.call("scene.edit", operation=operation, revision=revision)


@dataclass
class Object:
    """Scene snapshot and live commands for one object."""

    client: Client
    data: dict
    params: dict = field(default_factory=dict)
    state: dict = field(default_factory=dict)

    @property
    def id(self):
        return self.data["id"]

    @property
    def name(self):
        return self.data["name"]

    def play(self, clip, *, once=True, fade=0.2):
        return self.client.play(self.id, clip, once=once, fade=fade)

    def animation(self):
        return self.client.call("animation.get", id=self.id)

    def tint(self, r, g, b, a=1):
        return self.client.tint(self.id, [r, g, b, a])

    def expression(self, name, weight):
        return self.client.call("expression.set", id=self.id, name=name, weight=weight)

    def rotate_bone(self, bone, x, y, z):
        return self.client.call("bone.rotate", id=self.id, bone=bone, degrees=[x, y, z])

    def reset(self):
        """Clear all temporary overrides on this model, including other mods' changes."""
        return self.client.call("model.reset", id=self.id)

    def update(self, **fields):
        """Persist changes to scene.json. Avoid using this for per-frame animation."""
        return self.client.edit(dict(op="update", id=self.id, patch=fields))

    def set_component(self, name, *, enabled=True, **params):
        return self.client.edit(dict(op="component", id=self.id, name=name, action="set",
                                     component=dict(enabled=enabled, params=params)))

    def remove_component(self, name, *, inherit=False):
        action = "inherit" if inherit else "remove"
        return self.client.edit(dict(op="component", id=self.id, name=name, action=action))


class Mod:
    """One mod process, one Object and independent state per attached component."""

    def __init__(self, manifest="plugin.json", *, client=None):
        path = Path(manifest).resolve()
        definition = json.loads(path.read_text(encoding="utf-8-sig"))["component"]
        self.name = "mod:" + path.parent.name
        self.target = definition.get("target", "vrm")
        self.defaults = {k: v.get("default") for k, v in definition.get("params", {}).items()}
        self.client = client or Client()
        self.objects = {}
        self._handlers = {}
        self._timers = []
        self._cursor = None
        self._revision = None
        self._running = False

    def on(self, event):
        """Register a handler receiving (obj, event_dict)."""
        def register(func):
            self._handlers.setdefault(event, []).append(func)
            return func
        return register

    def every(self, seconds):
        """Register a periodic callback receiving (obj, elapsed_seconds)."""
        if not math.isfinite(seconds) or seconds <= 0:
            raise ValueError("Интервал должен быть положительным")
        def register(func):
            self._timers.append((seconds, func, {}))
            return func
        return register

    @staticmethod
    def _invoke(func, obj, arg):
        try:
            func(obj, arg)
        except OSError:
            raise
        except Exception:
            logging.exception("Ошибка обработчика %s для %s", func.__name__, obj.id)

    def _emit(self, obj, event, **info):
        for func in self._handlers.get(event, []):
            self._invoke(func, obj, {"event": event, "id": obj.id, **info})

    def _matches(self, obj):
        if self.target == "vrm":
            return obj.data["type"] == "model" and not (obj.data.get("file") or "").lower().endswith(".obj")
        return self.target in ("any", obj.data["type"])

    def _detach(self, key):
        obj = self.objects.pop(key)
        for _, _, times in self._timers:
            times.pop(key, None)
        self._emit(obj, "detach")

    def _sync(self):
        attached = set()
        for snapshot in self.client.objects():
            component = snapshot.data.get("components", {}).get(self.name)
            if not component or not component["enabled"] or not self._matches(snapshot):
                continue
            attached.add(snapshot.id)
            params = {**copy.deepcopy(self.defaults), **copy.deepcopy(component["params"])}
            obj = self.objects.get(snapshot.id)
            if obj is None:
                snapshot.params = params
                self.objects[snapshot.id] = snapshot
                self._emit(snapshot, "attach")
            else:
                obj.data = snapshot.data
                if obj.params != params:
                    previous, obj.params = obj.params, params
                    self._emit(obj, "changed", previous=previous)
        for key in self.objects.keys() - attached:
            self._detach(key)

    def poll(self):
        """Process new events once. Ignore interaction history from before startup."""
        batch = self.client.events(self._cursor or 0)
        if self._cursor is None or batch.get("revision") != self._revision or "revision" not in batch:
            self._sync()
            self._revision = batch.get("revision")
        if self._cursor is not None:
            for event in batch["events"]:
                obj = self.objects.get(event["id"])
                if obj is not None:
                    for func in self._handlers.get(event["event"], []):
                        self._invoke(func, obj, event)
        self._cursor = batch["cursor"]
        now = time.monotonic()
        for interval, func, times in self._timers:
            for key, obj in self.objects.items():
                elapsed = now - times.setdefault(key, now)
                if elapsed >= interval:
                    times[key] = now
                    self._invoke(func, obj, elapsed)

    def stop(self):
        self._running = False

    def run(self, interval=0.05):
        if not math.isfinite(interval) or not 0 < interval < 30:
            raise ValueError("Интервал опроса должен быть между 0 и 30 секундами")
        self._running = True
        with self.client:
            try:
                while self._running:
                    self.poll()
                    time.sleep(interval)
            except KeyboardInterrupt:
                pass
            finally:
                self._running = False
                self._cursor = None
                for key in list(self.objects):
                    self._detach(key)


_TEMPLATE = '''import logging
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "sdk" / "python"))
from ai_mate import Mod

logging.basicConfig(handlers=[logging.FileHandler("mod.log", encoding="utf-8")])
mod = Mod()


@mod.on("click")
def greet(obj, event):
    obj.state["clicks"] = obj.state.get("clicks", 0) + 1
    if obj.params["clip"]:
        obj.play(obj.params["clip"], fade=obj.params["fade"])


if __name__ == "__main__":
    mod.run()
'''


def create_mod(root, name):
    """Create a new extension, publishing the manifest after the script is ready."""
    if not name or not all(c.isalnum() or c in "_-" for c in name):
        raise ValueError("Используй буквы, цифры, дефис или подчёркивание")
    folder = Path(root) / "mods" / name
    folder.mkdir(parents=True, exist_ok=False)
    manifest = {
        "enabled": True,
        "command": [sys.executable, "main.py"],
        "component": {
            "name": name, "target": "vrm",
            "params": {
                "clip": {"type": "animation", "label": "Анимация", "default": "Reaction Friendly Wave.anim"},
                "fade": {"label": "Переход (с)", "min": 0, "max": 1, "step": 0.05, "default": 0.2},
            },
        },
    }
    (folder / "main.py").write_text(_TEMPLATE, encoding="utf-8")
    temporary = folder / "plugin.tmp"
    temporary.write_text(json.dumps(manifest, ensure_ascii=False, indent=2), encoding="utf-8")
    temporary.rename(folder / "plugin.json")
    return folder


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description="Создать мод AI Mate")
    parser.add_argument("command", choices=["new"])
    parser.add_argument("name")
    args = parser.parse_args()
    print(create_mod(Path(__file__).resolve().parents[2], args.name))

