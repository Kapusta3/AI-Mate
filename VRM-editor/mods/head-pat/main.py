"""Поглаживание по голове. Все размеры заданы в долях высоты головы."""
import math
import random


def smooth(value):
    t = min(1, max(0, value))
    return t * t * (3 - 2 * t)


def polygon(points, color):
    return {"points": points, "rgba": color}


def cursor(size):
    # A rounded, slightly inclined pointer with a soft violet edge.
    outline = [(0, 1), (0.03, 0), (0.12, -0.02), (0.81, 0.58),
               (0.8, 0.67), (0.48, 0.7), (0.19, 0.99), (0.1, 1.02)]
    shapes = []
    for scale, offset, color in [(1.2, 0.09, [33, 25, 55, 85]),
                                 (1.09, 0.04, [82, 74, 112, 180]),
                                 (1, 0, [247, 246, 255, 255])]:
        for part in (outline[:6], [outline[0], outline[1], *outline[5:]]):
            points = [[size * (x * scale - offset), size * (y * scale - offset * 0.3)]
                      for x, y in part]
            shapes.append(polygon(points, color))
    return shapes


class Hearts:
    def __init__(self):
        self.items = []
        self.delay = 0
        self.active = False

    def paint(self, head, active, dt):
        self.delay -= dt
        if active and (not self.active or self.delay <= 0):
            count = 1 if self.active else 2
            for i in range(min(count, 24 - len(self.items))):
                angle = math.radians(15 + 150 * (i + random.random()) / count)
                self.items.append((0, angle, random.uniform(1.1, 1.7), random.uniform(0.035, 0.055),
                                   random.uniform(0.04, 0.09), random.uniform(-18, 18)))
            self.delay = 1 / random.uniform(2.5, 4)
        self.active = active
        scale = head.get("arm_px", head["height"] * 2.5) / 0.45
        shapes, living = [], []
        for age, angle, life, width, speed, tilt in self.items:
            age += dt
            if age >= life:
                continue
            living.append((age, angle, life, width, speed, tilt))
            distance = 0.15 + speed * -math.expm1(-1.2 * age) / 1.2
            x = head["joint"][0] + scale * distance * math.cos(angle)
            y = head["joint"][1] - scale * (0.1 + distance * math.sin(angle) + 0.1 * age)
            a = math.radians(tilt + 10 * math.sin(2 * math.pi * 1.3 * age + angle))
            size = scale * width * smooth(age / 0.18) / 2
            c, s = size * math.cos(a), size * math.sin(a)
            points = [[x+u*c-v*s, y+u*s+v*c] for u,v in ((-1,-1),(1,-1),(1,1),(-1,1))]
            alpha = smooth(age / 0.25) * smooth((life - age) / 0.45)
            shapes.append(dict(sprite="heart", points=points, rgba=[255,255,255,round(255*alpha)]))
        self.items = living
        return shapes



def gesture(amount, tilt):
    arm = smooth(amount / 0.9)
    wrist = smooth((amount - 0.24) / 0.76)
    # Bring the forearm forward before bending it up beside the cheek.
    reach = math.sin(math.pi * wrist)
    targets = [
        ("leftUpperArm", "leftLowerArm", [0.12, -0.92, 0.38], arm),
        ("leftLowerArm", "leftHand", [-0.94, 0.09, 0.32], arm),
        ("leftHand", "leftIndexProximal", [-1, -0.26, 0.05], arm),
        ("rightUpperArm", "rightLowerArm", [-0.27, -0.85, 0.48], arm),
        ("rightLowerArm", "rightHand", [-0.16 + 0.12*tilt, 0.88, 0.49 + reach], wrist),
        ("rightHand", "rightIndexProximal", [-0.6, 0.66, 0.28], wrist),
    ]
    return [dict(bone=a, child=b, direction=d, weight=w) for a, b, d, w in targets]


class Stroke:
    def __init__(self):
        self.last = None
        self.travel = self.tilt = self.amount = 0.0
        self.hold = self.pose = self.velocity = self.angle = 0.0
        self.hearts = Hearts()

    def spring(self, target, dt):
        # Underdamped angular response. Substeps keep reversals stable at idle FPS.
        omega = math.tau * 1.6
        steps = max(1, math.ceil(dt * 120))
        for _ in range(steps):
            acc = omega**2 * (target - self.angle) - 2 * 0.45 * omega * self.velocity
            self.velocity += acc * dt / steps
            self.angle = max(-2.5, min(2.5, self.angle + self.velocity * dt / steps))

    def update(self, model, pointer, dt):
        params, head = model["params"], model["head"]
        radius = max(1, head["height"] * params.get("radius", 1))
        self.travel *= math.exp(-5 * dt)
        dx = 0
        if pointer is not None:
            cx, cy = (a + 0.68 * (b - a) for a,b in zip(head["joint"], head["crown"]))
            x = (pointer[0] - cx) / (radius * 0.64)
            y = (pointer[1] - cy) / (radius * 0.48)
            if x*x + y*y > 1:
                pointer = None
        if pointer is not None:
            if self.last is not None:
                dx = (pointer[0] - self.last[0]) / radius
                self.travel += min(0.14, abs(dx))
            self.tilt += (x - self.tilt) * -math.expm1(-10 * dt)
            self.hold = 0.18 if dx and self.travel >= 0.18 else max(0, self.hold - dt)
        else:
            self.travel = self.hold = 0
        self.last = pointer
        active = self.hold > 0
        self.amount = min(1, self.amount + dt / 0.25) if active else max(0, self.amount - dt / 0.9)
        level = smooth(self.amount)
        self.spring(-2.5 * math.tanh(dx / max(dt, 0.001) * 0.55) if active else 0, dt)
        layer = {}
        if pointer is not None and params.get("cursor", True):
            layer["cursor"] = cursor(max(17, min(32, radius * 0.17)))
        if params.get("hearts", True):
            layer["overlay"] = self.hearts.paint(head, active, dt)
        hands = params.get("gesture", False) and not model.get("busy")
        self.pose = min(1, self.pose + dt / 0.83) if hands and active else max(0, self.pose - dt / 0.69)
        if self.pose:
            layer["aim"] = gesture(self.pose, self.tilt)
        if level or abs(self.angle) > 0.001:
            factor = params.get("strength", 1)
            roll = (self.angle - 1.5 * self.tilt * level) * factor
            smile = next((k for k in ("happy","joy","fun") if k in model["expressions"]), None)
            layer.update(camera={"head": [0.5*level*factor, 0, roll]},
                         expressions={smile: 0.9*level} if smile else {},
                         weights={"attention": 1-level}, tags=["petted"] if active else [])
        return layer


def update(state, model, frame, dt):
    if frame["drag"] or frame["editing"] or "perch-return" in model["tags"]:
        state.clear()
        return
    if "stroke" not in state:
        state["stroke"] = Stroke()
    pointer = None if frame.get("pressed") or "click" in model["events"] else frame["pointer"]
    return state["stroke"].update(model, pointer, dt)
