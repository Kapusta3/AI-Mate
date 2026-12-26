import random


def update(state, model, frame, dt):
    if frame["drag"] or frame["editing"] or "perch-return" in model["tags"]:
        state.clear()
        return
    p = model["params"]
    layer = {"priority": 50}
    if "dblclick" in model["events"] and "elapsed" not in state:
        state["elapsed"] = 0
        if "seated" in model["tags"]:
            if p["seated"]:
                layer.update(play=p["seated"], fade=p["fade"])
        elif p["standingGestures"]:
            layer.update(play=random.choice(p["standingGestures"]), fade=p["standingFade"])
    if "elapsed" not in state:
        return layer
    t = state["elapsed"] + dt
    if t >= 1.25:
        state.clear()
        return layer
    state["elapsed"] = t
    head = model["head"]
    scale = head.get("arm_px", head["height"] * 2.5) / 0.45
    r = 0.05 * scale * min(1, t / 0.2)
    x = head["joint"][0]
    y = max(r, head["joint"][1] - scale * (0.36 + 0.02*t))
    alpha = min(1, t / 0.2, (1.25 - t) / 0.3)
    layer["overlay"] = [dict(sprite="call_mark", rgba=[255,255,255,round(255*alpha)],
                             points=[[x-r,y-r],[x+r,y-r],[x+r,y+r],[x-r,y+r]])]
    for name in ("surprised", "Brows up", "fun"):
        if name in model["expressions"]:
            layer["expressions"] = {name: 0.5 * alpha}
            break
    return layer
