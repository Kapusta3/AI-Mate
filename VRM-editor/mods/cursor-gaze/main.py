import math

DESKTOP = True


def smooth(a, b, x):
    t = min(1, max(0, (x - a) / (b - a)))
    return t * t * (3 - 2 * t)


def update(state, model, frame, dt):
    p, head = model["params"], model["head"]
    screen_x, screen_y = frame["cursor"]
    left, top = frame["desktop"]["origin"]
    fx, fy = head["face"]
    dx, dy = screen_x - (left + fx), screen_y - (top + fy)
    dist = math.hypot(dx, dy)
    r = p["radius"]
    facing = smooth(0, 0.5, head["facing"]) if frame["drag"] != model["id"] else 0
    gain = facing * smooth(4, r * 0.5, dist) * (1 - smooth(r * 0.6, r, dist)) / max(1, dist)
    dx, dy = dx * gain, dy * gain
    if facing and dist < r:
        if "anchor" in state and math.dist(state["anchor"], (screen_x, screen_y)) <= 6:
            state["held"] += dt
        else:
            state.update(anchor=(screen_x, screen_y), held=0)
    else:
        state.pop("anchor", None)
        state["held"] = 0
    phase = (state["held"] - p["pause"]) / 1.15
    tilt = 0
    if p["tilt"] and 0 < phase < 1:
        tilt = -min(1, max(-1, dx * 2)) * math.sin(math.pi * phase) * 8
    target = [dy * p["strength"] * 0.65, dx * p["strength"], tilt, dx, dy]
    prev = state.get("angles", [0] * 5)
    angles = [v + (old - v) * math.exp(-rate * dt)
              for old, v, rate in zip(prev, target, (10, 10, 10, 19, 19))]
    state["angles"] = angles
    axes = {"head": angles[:3]}
    expressions = {}
    eye = [0, 0, 0]
    for value, pos, neg, axis in [(angles[3], "lookLeft", "lookRight", 1),
                                  (angles[4], "lookDown", "lookUp", 0)]:
        name = pos if value >= 0 else neg
        if name in model["expressions"]:
            expressions[name] = abs(value) * 0.65
        elif pos not in model["expressions"] and neg not in model["expressions"]:
            eye[axis] = value * 7
    axes.update(leftEye=eye, rightEye=eye)
    return dict(channel="attention", camera=axes, expressions=expressions)
