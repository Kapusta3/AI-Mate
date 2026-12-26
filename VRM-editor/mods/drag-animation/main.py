import math
from collections import deque
from ctypes import WinDLL, byref, sizeof, Structure, wintypes


DESKTOP = True
GRAVITY = 1800
THROW_SPEED = 320
VELOCITY_WINDOW = 0.1
SOLE_CLEARANCE = 3
LANDING_FADE = 0.45
LANDING_DURATION = 0.8


def ease(progress):
    t = min(1, max(0, progress))
    return t * t * (3 - 2 * t)


class MonitorInfo(Structure):
    _fields_ = [("size", wintypes.DWORD), ("monitor", wintypes.RECT),
                ("work", wintypes.RECT), ("flags", wintypes.DWORD)]


user32 = WinDLL("user32", use_last_error=True)
user32.MonitorFromPoint.argtypes = (wintypes.POINT, wintypes.DWORD)
user32.MonitorFromPoint.restype = wintypes.HMONITOR
user32.GetMonitorInfoW.argtypes = (wintypes.HMONITOR, wintypes.LPVOID)
user32.GetMonitorInfoW.restype = wintypes.BOOL


def start_throw(samples, model, frame):
    start, sx, sy = samples[0]
    now, left, top = samples[-1]
    elapsed = now - start
    head = model["head"]
    if elapsed <= 0 or head["hips"] is None or head["feet"] is None:
        return None
    interval = max(0.025, elapsed)
    vx, vy = (left - sx) / interval, (top - sy) / interval
    if math.hypot(vx, vy) < THROW_SPEED:
        return None

    hip_x = head["hips"][0]
    cx, cy = frame["cursor"]
    floor = frame["desktop"]["cursor_floor"]
    monitor = user32.MonitorFromPoint(wintypes.POINT(cx, cy), 2)
    info = MonitorInfo(size=sizeof(MonitorInfo))
    limits = None
    if user32.GetMonitorInfoW(monitor, byref(info)):
        # Bound the character's center to the monitor where it was released.
        limits = info.work.left - hip_x, info.work.right - 1 - hip_x
    launch_x = max(-500, min(500, vx * 0.4))
    launch_y = max(-350, min(350, vy * 0.4))
    return now, left, top, launch_x, launch_y, floor, limits


def landing_animation(clip, speed):
    name = (clip or "").split("/")[-1]
    if name not in ("Soft Landing.fbx", "Panel Landing Soft.fbx"):
        return clip
    if speed < 600:
        return "Panel Landing Light.fbx"
    if speed < 900:
        return "Panel Landing Medium.fbx"
    if speed < 1250:
        return "Panel Landing Soft.fbx"
    return "Panel Landing Deep.fbx"


def throw_placement(flight, model, frame, standing_foot=None):
    start, left, top, vx, vy, floor, limits = flight
    t = max(0, frame["time"] - start)
    x = left + vx * t
    if limits is not None:
        x = max(limits[0], min(limits[1], x))
    y = top + vy * t + 0.5 * GRAVITY * t * t
    foot = model["head"]["feet"]
    hips = model["head"]["hips"]
    if foot is None or hips is None:
        return None, None
    center_x = x + hips[0]
    ground = floor
    for surface in frame["desktop"]["surfaces"]:
        left_edge, top_edge, right_edge, bottom = surface["rect"]
        if (surface["taskbar"] and left_edge <= center_x < right_edge
                and right_edge - left_edge > bottom - top_edge
                and top_edge <= floor <= bottom + (bottom - top_edge)):
            ground = min(ground, top_edge)
    # Foot landmarks are bone centers, slightly above the visible soles.
    ground_y = math.floor(ground - max(foot, standing_foot or foot) - SOLE_CLEARANCE)
    landed = y >= ground_y and vy + GRAVITY * t >= 0
    return [round(x), min(round(y), ground_y)], ground if landed else None


def update(state, model, frame, dt):
    params = model["params"]
    held = frame["drag"] == model["id"]
    foot = model["head"]["feet"]
    if (not frame["drag"] and "dragend" not in model["events"]
            and "flight" not in state and "landing" not in state
            and foot is not None and not model.get("busy") and "seated" not in model.get("tags", [])):
        state["standing_foot"] = foot
    samples = state.setdefault("samples", deque())
    if not params["throwEnabled"] or frame["editing"] or frame["drag"]:
        state.pop("flight", None)
        state.pop("landing", None)
    if not params["throwEnabled"] or frame["editing"]:
        samples.clear()
    if params["throwEnabled"] and not frame["editing"] and (held or "dragend" in model["events"]):
        now = frame["time"]
        if held and not samples and "last_idle_sample" in state:
            samples.append(state["last_idle_sample"])
        samples.append((now, *frame["desktop"]["origin"]))
        while len(samples) > 1 and samples[0][0] < now - VELOCITY_WINDOW:
            samples.popleft()
        if not held and not frame["drag"]:
            launch = start_throw(samples, model, frame)
            if launch is not None:
                state["flight"] = launch
    if not held:
        samples.clear()
        state["last_idle_sample"] = frame["time"], *frame["desktop"]["origin"]
    flight = state.get("flight")
    placement = None
    landing_clip = None
    if flight is not None:
        placement, floor = throw_placement(flight, model, frame, state.get("standing_foot"))
        if floor is not None:
            # Evaluate vertical speed at contact, independent of frame overshoot.
            drop = max(0, placement[1] - flight[2])
            speed = math.sqrt(flight[4] ** 2 + 2 * GRAVITY * drop)
            landing_clip = landing_animation(params["landingAnimation"], speed)
            state["landing"] = placement, floor, frame["time"], state.get("yaw", 0)
            state.pop("flight")
        elif placement is None:
            state.pop("flight")
    elif "landing" in state:
        (x, initial_y), floor, contact, _ = state["landing"]
        elapsed = frame["time"] - contact
        if foot is not None:
            support_y = math.floor(floor - foot - SOLE_CLEARANCE)
            # Unfold the legs above the panel before following the planted feet.
            weight = ease((elapsed - 0.31) / 0.09)
            placement = [x, min(support_y, round(initial_y + (support_y - initial_y) * weight))]
        if frame["time"] - contact >= max(LANDING_DURATION, params["turnTime"], params["fade"]) + 0.25:
            state.pop("landing")

    cursor_x = frame["cursor"][0]
    reference_x = state.get("cursor_x", cursor_x)
    direction = state.get("direction", 0)
    if not held:
        reference_x = cursor_x
        if "flight" not in state:
            direction = 0
        elif flight[3]:
            direction = 1 if flight[3] > 0 else -1
    elif abs(cursor_x - reference_x) >= 3:
        direction = 1 if cursor_x > reference_x else -1
        reference_x = cursor_x
    state["cursor_x"] = reference_x
    state["direction"] = direction
    target = direction * abs(params["turn"])
    duration = params["turnTime"]
    decay = math.exp(-4 * dt / duration) if duration > 0 else 0
    yaw = target + (state.get("yaw", 0) - target) * decay
    twist = 0
    if "landing" in state:
        _, _, contact, heading = state["landing"]
        elapsed = frame["time"] - contact
        # Turn the legs while the airborne pose blends out. Let the chest follow.
        progress = ease(elapsed / max(0.36, duration))
        yaw = heading * (1 - progress)
        twist = heading * 0.28 * (progress - ease(elapsed / max(0.74, duration)))
    state["yaw"] = yaw if abs(yaw) > 0.01 else 0
    out = dict(yaw=state["yaw"], priority=100, fade=params["fade"],
               loop_clip=params["animation"] if held or "flight" in state else None)
    if held and frame.get("lifted"):
        out["fade"] = 0.5
    if twist:
        out["bones"] = {"spine": [0, twist * 0.45, 0], "chest": [0, twist * 0.55, 0]}
    if placement is not None:
        out.update(placement={"position": placement}, tags=["drag-throw"])
        if "flight" not in state:
            out["transition"] = max(params["fade"], LANDING_FADE)
    elif params["landingAnimation"] and not held and not frame["editing"]:
        out["tags"] = ["adaptive-landing"]
        impact = next((tag.partition(":")[2] for tag in model.get("tags", [])
                       if tag.startswith("impact-speed:")), "")
        if impact.isdecimal() and impact != state.get("impact"):
            landing_clip = landing_animation(params["landingAnimation"], float(impact))
        state["impact"] = impact
    else:
        state.pop("impact", None)
    if landing_clip:
        out.update(play=landing_clip, blend_out=LANDING_FADE)
    out.setdefault("tags", []).append("hold-lift")
    return out
