import random

BREATH = "idle_breathe.fbx"
COMMON = {BREATH, "idle_wait.fbx", "idle_armup.fbx"}


def update(state, model, frame, dt):
    p = model["params"]
    if frame["drag"] or {"seated", "falling", "perch-return", "drag-throw"}.intersection(model["tags"]):
        if "wait" in state:
            state["wait"] = 0
        return
    if model["busy"]:
        return
    if "wait" not in state:
        state.update(wait=random.uniform(p["minDelay"], p["maxDelay"]), last=BREATH)
    state["wait"] -= dt
    if state["wait"] > 0:
        return
    clips = {path.split("/")[-1]: path for path in p["animations"]}
    if len(clips) > 1:
        clips.pop(state["last"], None)
    if not clips:
        return
    name = random.choices(list(clips), weights=[100 if n in COMMON else 15 for n in clips])[0]
    state["last"] = name
    state["wait"] = random.uniform(p["minDelay"], p["maxDelay"])
    if name == BREATH:
        return
    return dict(play=clips[name], fade=p["fade"])
