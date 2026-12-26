# Constant layer: refresh well within the host's 250 ms timeout.
FRAME_INTERVAL = 0.06


def update(state, model, frame, dt):
    return {"transition": model["params"]["minDuration"]}
