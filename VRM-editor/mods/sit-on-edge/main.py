import math
import random

DESKTOP = True
owner = None


def covered(surfaces, x, y):
    return any(left <= x < right and top <= y < bottom
               for left, top, right, bottom in (s["rect"] for s in surfaces))


def attach(state, surface):
    state.clear()
    state.update(mode="seated", surface=surface["id"], edge=surface["edge"],
                 taskbar=surface.get("taskbar", True),
                 left=surface.get("rect", [0])[0])


RARE = {"sit_swinglegs", "sit_toes", "sit_handbetween"}
MOODS = {"sad": {"sit_legsup", "sit_listless", "sit_sorrow"}, "surprised": {"sit_legsup"}}


def seated_pose(state, model, frame, dt, out):
    p = model["params"]
    mood = p.get("mood", "auto")
    if mood == "auto":
        mood = next((m for m in MOODS if m in model["tags"] or "mood:" + m in model["tags"]), None)
    if "pose" in state:
        out["loop_clip"] = state["pose"]
    if model["busy"]:
        return
    if "pose" in state and not state.get("leaving"):
        state["wait"] -= dt
        if state["wait"] > 0 and state["mood"] == mood:
            return
        if state["end"]:
            state["leaving"] = True
            out["play"] = state["end"]
            return
    choices = {path.rsplit("/", 1)[-1].rsplit(".", 1)[0]: path
               for path in p["variations"] if path in frame["assets"]}
    allowed = MOODS.get(mood, choices.keys() - set.union(*MOODS.values()))
    pool = [n for n in choices if n in allowed] or list(choices)
    if not pool:
        return
    if len(pool) > 1 and state.get("last") in pool:
        pool.remove(state["last"])
    name = random.choices(pool, weights=[15 if n in RARE else 100 for n in pool])[0]
    clip = choices[name]
    start, end = (clip[:-4] + suffix + ".fbx" for suffix in ("_start", "_end"))
    phased = start in frame["assets"] and end in frame["assets"]
    single = name == "sit_lookingaround"
    state.update(last=name, leaving=False, mood=mood, end=end if phased else None,
                 pose=p["animation"] if single else clip,
                 wait=0 if single else random.uniform(p["minDelay"], p["maxDelay"]))
    out["loop_clip"] = state["pose"]
    if phased or single:
        out["play"] = start if phased else clip



def candidate(desktop, p, x, probe, hip, floor):
    # Probe the visible edge in Z order, not the top of a maximized window.
    matches = []
    surfaces = desktop["surfaces"]
    for i, s in enumerate(surfaces):
        left, _, right, bottom = s["rect"]
        if s["taskbar"] or not p["windows"] or not left <= x < right or s["edge"] >= bottom:
            continue
        d = min(abs(s["edge"] - probe), abs(s["edge"] - hip))
        if d <= p["snapDistance"] and not covered(surfaces[:i], x, s["edge"] + 1):
            matches.append((d, i, s))
    if matches:
        return min(matches)[2]
    if p["taskbar"] and max(hip, probe) >= floor - p["floorSnap"]:
        return dict(id=0, edge=floor, taskbar=True)


def return_to_bar(state, model, desktop, left, top, dt):
    p = model["params"]
    phase = state["mode"]
    clip = phase + ".fbx"
    if model.get("finished") and model.get("playing", "").endswith("/" + clip):
        if phase == "portal_disappear":
            phase = "portal_appear"
            state["edge"] = desktop["floor"]
        elif phase == "portal_appear" and p["taskbar"]:
            phase = "perch_down"
        else:
            if p["taskbar"]:
                attach(state, dict(id=0, edge=state["edge"], taskbar=True))
            else:
                state["mode"] = "free"
            return None
        state["mode"] = phase
        clip = phase + ".fbx"
    # Move the overlay only at the hidden endpoint. Never follow the animated hips
    # during the jump: doing so cancels its vertical motion.
    floor_y = model["head"].get("floor_y", desktop["size"][1] * 0.9)
    target = state["edge"] - floor_y
    if phase == "portal_disappear":
        target = top + (target - top) * -math.expm1(-dt / 0.08)
    elif phase == "perch_down":
        target = state["edge"] - model["head"]["hips"][1] - p["seatOffset"]
    return dict(priority=90, loop_clip=clip, hold_last=True, tags=["perch-return"],
                fade={"portal_disappear": 0.25, "portal_appear": 0, "perch_down": 0.3}[phase],
                placement=dict(position=[left, round(target)], topmost=True))


def update(state, model, frame, dt):
    global owner
    key, p, head = model["id"], model["params"], model["head"]
    desktop = frame["desktop"]
    if owner not in frame["models"]:
        owner = None
    if not (p["windows"] or p["taskbar"]) or not head["hips"] or "drag-throw" in model["tags"]:
        if owner == key:
            owner = None
        state.clear()
        return
    if frame["editing"]:
        return
    left, top = desktop["origin"]
    width, height = desktop["size"]
    hx, hy = head["hips"]
    held = frame["drag"] == key
    release = "dragend" in model["events"] and not held
    now = frame["time"]
    if frame["drag"] and not held:
        state.clear()
        return
    if held or release:
        raw_x, raw_y = frame.get("drag_origin") or (left, top)
        x = raw_x + hx
        # A horizontal slide on the same ledge keeps the current seated cycle.
        if state.get("mode") == "seated":
            stationary_lift = frame.get("lifted") and "slide_y" not in state
            start_y = state.setdefault("slide_y", raw_y)
            rect = state.get("rect")
            if held and (stationary_lift or abs(raw_y - start_y) > p["verticalBand"]
                         or (rect and not rect[0] <= x < rect[2])):
                state.clear()
                state["cooldown"] = now + 0.15
            else:
                left = raw_x
                state["offset_x"] = left - state["left"]
        if state.get("mode") != "seated":
            owner = None
            if state.get("mode") != "probing":
                cooldown = state.get("cooldown", 0)
                state.clear()
                state.update(mode="probing", cooldown=cooldown)
            surface = candidate(desktop, p, x, raw_y + height * 0.54, raw_y + hy,
                                desktop["cursor_floor"])
            if not surface or now < state["cooldown"]:
                state.pop("candidate", None)
                if release:
                    state.clear()
                return
            if state.get("candidate") != surface["id"]:
                state.update(candidate=surface["id"], since=now)
            if held and now - state["since"] < p["holdSeconds"]:
                return dict(bones={"head": [8.6, 0, 0]}) if p["lookAtEdge"] else None
            owner = key
            attach(state, surface)
            state["slide_y"] = raw_y
            left = raw_x
        if release:
            state.pop("slide_y", None)
    if owner != key or state.get("mode") in (None, "free", "probing"):
        return
    if state["mode"] != "seated":
        stage = return_to_bar(state, model, desktop, left, top, dt)
        if stage or state["mode"] != "seated":
            return stage

    taskbar_seat = state["taskbar"]
    rect = None
    if taskbar_seat:
        if not p["taskbar"]:
            state.clear()
            owner = None
            return
        state["edge"] = desktop["cursor_floor" if held else "floor"]
    else:
        surface = next((s for s in desktop["surfaces"] if s["id"] == state["surface"]), None)
        if not p["windows"]:
            state.clear()
            owner = None
            return
        if not surface:
            if held:
                state.clear()
                owner = None
                return
            state.update(mode="portal_disappear", surface=0)
            return return_to_bar(state, model, desktop, left, top, dt)
        rect = state["rect"] = surface["rect"]
        left = rect[0] + state.setdefault("offset_x", left - state["left"])
        state.update(left=rect[0], edge=surface["edge"])

    edge = state["edge"]
    target = edge - p["seatOffset"] - hy
    # Smooth the pose change without adding lag to native window tracking.
    error = target - top
    y = round(target if abs(error) < 2 else top + error * -math.expm1(-dt / 0.04))
    placement = dict(position=[left, y], input_bottom=edge, during_drag=held, topmost=taskbar_seat)
    if rect:
        placement["surface"] = dict(id=state["surface"], left=rect[0], edge=edge)
        if edge < rect[3]:
            placement["occlusion"] = [(rect[0]-left)/width, 1-(rect[3]-y)/height,
                                      (rect[2]-left)/width, 1-(edge-y)/height]
    swing = math.sin(now) * 7.45 if p["swingFeet"] else 0
    out = dict(priority=110 if held else 20, track=state["surface"], fade=p["fade"],
               placement=placement, tags=["seated"], loop_clip=p["animation"], bones={
                   "leftLowerLeg": [swing, 0, 0], "rightLowerLeg": [-swing, 0, 0]})
    seated_pose(state, model, frame, dt, out)
    return out
