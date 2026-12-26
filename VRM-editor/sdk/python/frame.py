"""Run one Python mod in its own process. No game-specific behaviour belongs here."""
import copy
import json
import os
from pathlib import Path
import runpy
import sys
import time

sys.path.insert(0, str(Path(__file__).resolve().parent))
from ai_mate import Client


def run(entry):
    folder = entry.parent
    sys.path.insert(0, str(folder))
    os.chdir(os.environ["AI_MATE_PROJECT"])
    mod = runpy.run_path(str(entry))
    manifest = json.loads((folder / "plugin.json").read_text(encoding="utf-8"))
    name = folder.name
    if manifest.get("scope") != "scene":
        name = "mod:" + name
    defaults = {k: v.get("default") for k, v in manifest["component"]["params"].items()}
    layers, states = {}, {}
    after = last = track = None
    metadata = {}
    interval = min(0.08, max(0.0, float(mod.get("FRAME_INTERVAL", 0))))
    with Client() as client:
        assets = set()
        refresh = 0
        while True:
            if mod.get("DESKTOP") and time.monotonic() >= refresh:
                files = client.call("assets.list")
                assets = set(files) | {Path(f).name for f in files}
                refresh = time.monotonic() + 5
            known = {key: data[0] for key, data in metadata.items()}
            frame = client.call("pose.frame", knownMetadata=known, component=name, layers=layers, after=after,
                                desktop=mod.get("DESKTOP", False), track=track)
            frame["assets"] = assets
            now = frame["time"]
            dt = max(0, min(0.1, now - last)) if last is not None else 0
            last, after = now, frame["seq"]
            if frame.get("paused"):
                for layer in layers.values():
                    layer.pop("play", None)
                time.sleep(0.03)
                continue
            models = frame["models"]
            metadata = {k: metadata[k] for k in models if k in metadata}
            states = {key: states.get(key, {}) for key in models}
            layers, track = {}, None
            for key, model in models.items():
                version = model.get("metadataVersion")
                if version is not None:
                    if "params" in model:
                        metadata[key] = (version, copy.deepcopy(model["params"]), model["expressions"][:])
                    else:
                        _, params, expressions = metadata[key]
                        model["params"] = {k: copy.deepcopy(v) if isinstance(v, (list, dict)) else v
                                           for k, v in params.items()}
                        model["expressions"] = expressions[:]
                model["id"] = key
                model["params"] = {**defaults, **(model["params"] or {})}
                model["events"] = [e["event"] for e in reversed(frame.get("events", []))
                                   if e["id"] == key]
                result = mod["update"](states[key], model, frame, dt) or {}
                if "track" in result:
                    track = result.pop("track")
                for field in ("play", "loop_clip"):
                    clip = result.get(field)
                    if clip and Path(clip).name == clip and (folder / "assets" / clip).is_file():
                        result[field] = f"mods/{folder.name}/{clip}"
                layers[key] = result
            if not models:
                time.sleep(0.1)
            elif interval and known:
                time.sleep(interval)


if __name__ == "__main__":
    run(Path(sys.argv[1]).resolve())
