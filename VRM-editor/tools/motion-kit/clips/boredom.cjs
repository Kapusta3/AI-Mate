const {
  fs,
  g,
  bin,
  T,
  V,
  Q,
  D,
  R,
  B,
  P,
  W,
  set,
  S,
  mix,
  basis,
  solve,
  feet,
  bones,
} = require("../rig.cjs");
const raw = require("./fine.json");
const clamp = (x, a, b) => Math.max(a, Math.min(b, x));
function smooth(frame, fn, sigma = 3.1) {
  let v = 0,
    w = 0;
  for (let d = -Math.ceil(sigma * 3); d <= sigma * 3; d++) {
    let a = fn(raw[clamp(frame + d, 0, 694)]),
      b = Math.exp(-0.5 * (d / sigma) ** 2);
    if (Number.isFinite(a)) {
      v += a * b;
      w += b;
    }
  }
  return v / w;
}
function curve(x, keys) {
  for (let i = 1; i < keys.length; i++) {
    let [a, u] = keys[i - 1],
      [b, v] = keys[i];
    if (x <= b) {
      let [p, q] = keys[Math.max(0, i - 2)],
        [r, s] = keys[Math.min(i + 1, keys.length - 1)],
        f = clamp((x - a) / (b - a), 0, 1);
      return (
        mix(u, v, S(f)) +
        (b - a) * f * (1 - f) * (((1 - f) * (v - q)) / (b - p) - (f * (s - u)) / (r - a))
      );
    }
  }
  return keys.at(-1)[1];
}
function pose(t) {
  let f = Math.round(t * 60),
    step = (a, b) => S((t - a) / (b - a)),
    hold = (a, b, c, d) => step(a, b) - step(c, d),
    idle = hold(1.95, 2.4, 8.6, 9.12),
    k = hold(1.43, 1.97, 9.05, 9.49),
    fade = hold(0, 0.52, 10.64, 11.58);
  let height = smooth(f, (d) => d.foot[5] - d.head[4], 2.2),
    base = curve(f, [
      [0, 626],
      [35, 631],
      [67, 651],
      [121, 650],
      [535, 650],
      [590, 646],
      [630, 621],
      [695, 625],
    ]);
  let h = clamp((base - height) / 253, 0, 1) * hold(1.1, 1.32, 9.69, 9.95);
  let hairX = fade * (smooth(f, (d) => d.head[0], 3.7) + 4),
    eyeY = smooth(f, (d) => d.eye?.[1] - d.head[4], 4);
  let handMid = (j) => smooth(j, (d) => (d.hands[0]?.[0] + d.hands[1]?.[0]) * 0.5);
  let wave = clamp((handMid(f) || 0) / 15, -1, 1) * hold(3.62, 3.98, 7.06, 7.68);
  let body = clamp(hairX / 15, -1, 1),
    tilt = (hairX * 0.55 - wave * 2) * idle;
  let lean = h * 44 + hold(1.01, 1.66, 1.73, 2.22) * 8 + hold(8.82, 9.28, 9.34, 9.91) * 10;
  let pitch = clamp(1 - (eyeY - 66) * 1.13, -20, 4) * fade;
  let hipY = 0.763 - 0.474 * h;
  B[1].position.set(-body * 0.009, hipY, 0.138 * h + 0.042 * hold(1.31, 1.78, 9, 9.7) * (1 - h));
  set(1, R(-lean * 0.28));
  set(2, R(-lean * 0.64, 1.2 * body, body));
  set(3, R(-lean, 2.6 * body, body * 1.6));
  set(16, R(-lean * 0.45, 6 * wave, tilt * 0.52));
  set(17, R(pitch, 10 * wave + body, tilt));
  let top = P(17).add(V(0, 0.162, 0).applyQuaternion(W(17)));
  B[1].position.x += clamp(-hairX * 0.00187 - top.x, -0.012, 0.012);
  for (let s of [-1, 1]) {
    let i = s < 0 ? 59 : 85;
    solve(s < 0 ? 125 : 129, feet[(s + 1) / 2], V(-0.05 * s, 0, -1), s);
    let u = f + (f > 530 ? -s * 1.65 : s * 0.6);
    let l = clamp(
      curve(u, [
        [0, 0],
        [30, 0.003],
        [42, 0.048],
        [49, 0.13],
        [60, 0.345],
        [72, 0.602],
        [83, 0.855],
        [96, 1],
        [540, 1],
        [550, 0.958],
        [556, 0.849],
        [565, 0.57],
        [575, 0.293],
        [585, 0.105],
        [598, 0.012],
        [607, 0],
        [695, 0],
      ]),
      0,
      1,
    );
    let spread = Math.sin(l * Math.PI);
    B[i - 1].quaternion.copy(R(0, s * (19 * l + 3 * spread), s * mix(-9, 2, l)));
    let head = P(17),
      target = head
        .clone()
        .add(V(s * 0.051, -0.026 + 0.023 * h, -0.098 - 0.009 * h).applyQuaternion(W(17)));
    let relax = hold(9.4, 9.98, 10.06, 10.65);
    let rest = P(i).add(
      V(s * (0.115 + 0.011 * hold(9.86, 10.11, 10.23, 10.8)), -0.379 + 0.008 * relax, -0.054),
    );
    let mid = V(B[1].position.x + s * 0.092, P(i).y - 0.151, P(i).z - 0.228);
    let goal = new T.CatmullRomCurve3([rest, mid, target], false, "catmullrom", 0.52).getPoint(l);
    goal.x += s * 0.019 * spread * spread * (1 - l);
    let side = s < 0 ? 1 : 0,
      weight = hold(1.42, 1.82, 9.09, 9.35);
    let x = smooth(f, (d) => d.hands[side]?.[0]),
      y = smooth(f, (d) => d.hands[side]?.[1] - d.head[4]);
    let angle = clamp((Math.abs(x || 56) - 35) / 35, 0, 1);
    let open = mix(0.7, 0.4 + 0.7 * angle, weight);
    let dir = new T.CatmullRomCurve3(
      [
        V(s * 0.06, -1, -0.08),
        V(-s * 0.64, -0.42, -0.75),
        V(-s * 0.44, 0.65, -0.59),
        V(-s * 0.04, 1, -0.05),
        V(s * open, 0.81, 0.07).applyQuaternion(W(17)),
      ],
      false,
      "catmullrom",
      0.5,
    ).getPoint(l);
    let hand = basis(dir.multiplyScalar(s), V(s, -0.3, -0.46 * l));
    if (weight > 0) {
      let knuckle = V(s * 0.063, 0.001, -0.009).applyQuaternion(hand);
      let tx = -x * 0.00186 - knuckle.x,
        ty = top.y + 0.095 * (top.z - goal.z - knuckle.z) - y * 0.00186 - knuckle.y;
      goal.x += weight * clamp(tx - goal.x, -0.035, 0.035);
      goal.y += weight * clamp(ty - goal.y, -0.022, 0.024);
    }
    solve(
      i,
      goal,
      V(s * (0.38 + 1.35 * spread - 0.38 * k) + 0.2 * wave, -l * 1.6, 0.72 - 0.64 * l),
      s,
      hand,
    );
    let breathe = 0.9 * wave * s;
    for (let j = 0; j < 4; j++)
      for (let n = 0; n < 3; n++)
        B[i + 3 + 3 * j + n].quaternion.copy(
          R(
            0,
            s * (n ? 0 : [6, -8, 2, -3][j]),
            -s * ((1 - l) * (12 + 2 * j) + l * (5 + 1.6 * j + 1.5 * breathe)),
          ),
        );
    B[i + 15].quaternion.copy(R(12, s * 6, -s * (16 - 6 * l)));
  }
  let cloth = h + 0.23 * h * (1 - h);
  for (let j = 135; j <= 175; j += 4) {
    B[j].quaternion.copy(
      R(
        (j === 175 ? 110 : [113, 116, 88, 17, -16][Math.floor((j - 135) / 8)]) * cloth,
        0,
        j === 175 ? 0 : (j % 8 === 7 ? -1 : 1) * [0, 3, 7, 10, 7][Math.floor((j - 135) / 8)] * cloth,
      ),
    );
    B[j + 3].quaternion.copy(R((j <= 147 || j === 175 ? -108 : -15) * cloth));
  }
}
module.exports = { frames: 695, baked: true, pose };
