const {
  B,
  P,
  W,
  V,
  R,
  Q,
  T,
  D,
  basis,
  solve,
  set,
  S,
  mix,
} = require("../rig.cjs");
const data = require("./chin-track.json");
const frames = 1694;
function track(f) {
  let a = Array(7).fill(0),
    w = 0;
  for (let d = -9; d <= 9; d++) {
    let row = data[Math.max(0, Math.min(f + d, frames - 1))],
      span = row[4] - row[2];
    if (span < 23 || span > 46 || Math.abs(row[5] - row[3]) > 27) continue;
    let k = Math.exp((-d * d) / 22);
    w += k;
    for (let j = 0; j < a.length; j++) a[j] += row[j] * k;
  }
  return w ? a.map((x) => x / w) : track(f - 1);
}
function aim(i, d) {
  set(
    i,
    Q().setFromUnitVectors(
      B[i + 1].position.clone().normalize(),
      d.normalize(),
    ),
  );
}
function interp(f, keys) {
  let j = keys.findIndex((k) => k[0] >= f);
  if (j <= 0) return V(...keys.at(j).slice(1));
  let a = keys[j - 1],
    b = keys[j],
    p = keys[Math.max(0, j - 2)],
    q = keys[Math.min(j + 1, keys.length - 1)];
  let t = (f - a[0]) / (b[0] - a[0]);
  return V(
    ...[1, 2, 3].map(
      (k) =>
        mix(a[k], b[k], S(t)) +
        t *
          (1 - t) *
          (b[0] - a[0]) *
          (((1 - t) * (b[k] - p[k])) / (b[0] - p[0]) -
            (t * (q[k] - a[k])) / (q[0] - a[0])),
    ),
  );
}
function pose(time) {
  let f = Math.round(time * 60),
    step = (a, b) => S((f - a) / (b - a)),
    hold = (a, b, c, d) => step(a, b) - step(c, d);
  let [cx, top, lx, ly, rx, ry, shoe] = track(f),
    ex = (lx + rx) / 2,
    ey = (ly + ry) / 2;
  let home = step(1650, 1694),
    initial = track(0);
  [cx, top, lx, ly, rx, ry, shoe] = [cx, top, lx, ly, rx, ry, shoe].map(
    (x, i) => mix(x, initial[i], home),
  );
  ex = (lx + rx) / 2;
  ey = (ly + ry) / 2;
  let roll = (Math.atan2(ry - ly, rx - lx) / D) * 0.9,
    yaw = Math.max(-28, Math.min(31, (ex - cx) * 1.24 + roll * 0.53)),
    pitch = (72 - (ey - top)) * 0.85;
  let reach = hold(313, 410, 1465, 1540),
    lean = hold(360, 466, 1440, 1510),
    support = hold(395, 460, 1445, 1490),
    rest = hold(311, 388, 1488, 1637);
  let breath = Math.sin(time * 2.35) * 1.2 * (1 - home),
    turn = reach * 25 + 4 + yaw * 0.14;
  B[1].position.set(0, 0.477, 0);
  let offset = (-shoe - 46) / 12;
  aim(125, V(0.016, -0.026, -0.292));
  aim(126, V(0.032, -0.299, 0.069));
  set(127, R(0, -12, 0));
  aim(129, V(-0.12 - 0.007 * offset, 0.068, -0.255));
  aim(130, V(0.138 + 0.026 * offset, -0.269, -0.085));
  set(131, R(-26, -13, 7));
  let bend = 7 + lean * 24 + breath * 0.45 + hold(1510, 1595, 1610, 1665) * 6;
  set(2, R(-bend * 0.47, turn * 0.42, -ex * 0.12));
  set(3, R(-bend, turn, -ex * 0.23 + reach * 3));
  set(16, R(-bend * 0.35, yaw * 0.6, roll * 0.38));
  set(17, R(pitch, yaw, roll));
  // Drive the lateral position of the head from the eye line while keeping the pelvis seated.
  let eye = P(17).add(V(0, 0.04, -0.071).applyQuaternion(W(17)));
  let adjust = Math.max(-14, Math.min(14, (eye.x + ex * 0.00162) * 239));
  set(2, R(-bend * 0.47, turn * 0.42, -ex * 0.12 + adjust));
  set(3, R(-bend, turn, -ex * 0.23 + reach * 3 + adjust));
  set(16, R(-bend * 0.35, yaw * 0.6, roll * 0.38));
  set(17, R(pitch, yaw, roll));
  for (let s of [-1, 1]) {
    let i = s < 0 ? 59 : 85,
      left = s < 0;
    B[i - 1].quaternion.copy(R(0, s * (left ? 22 : 14), s * (-6 + reach * 5)));
    let wrist, dir, back, pole, curl;
    if (left) {
      let contact = P(17).add(V(-0.024, -0.079, -0.102).applyQuaternion(W(17)));
      let raised = hold(363, 384, 394, 435),
        index = hold(660, 721, 747, 774) + hold(1435, 1483, 1500, 1538);
      let k = hold(347, 419, 1442, 1518);
      let base = interp(f, [
        [0, 0.001, 0.544, -0.329],
        [307, 0.001, 0.544, -0.329],
        [330, 0.022, 0.578, -0.294],
        [346, 0.018, 0.667, -0.283],
        [362, -0.018, 0.759, -0.231],
        [389, -0.096, 0.796, -0.189],
        [415, -0.071, 0.737, -0.213],
        [1435, -0.05, 0.72, -0.245],
        [1480, 0.014, 0.727, -0.27],
        [1502, 0.043, 0.654, -0.32],
        [1529, -0.002, 0.538, -0.306],
        [1555, 0.005, 0.549, -0.343],
        [1625, 0.012, 0.55, -0.33],
        [1694, 0.001, 0.544, -0.329],
      ]);
      wrist = base.lerp(contact, support);
      let lift = hold(310, 375, 1480, 1533);
      dir = interp(f, [
        [0, 0.55, -0.81, -0.16],
        [310, 0.55, -0.81, -0.16],
        [345, 0.96, -0.3, 0],
        [367, 0.9, 0.22, 0.06],
        [389, 0.53, 0.83, 0.08],
        [418, 0.08, 1, 0.04],
        [648, 0.05, 1, 0.04],
        [718, 0.83, 0.6, 0.02],
        [776, 0.6, 0.81, 0.05],
        [894, 0.47, 0.86, 0.06],
        [961, 0.03, 1, 0.1],
        [1134, 0.08, 1, 0.05],
        [1220, 0.6, 0.81, 0],
        [1326, 0.59, 0.81, 0],
        [1390, 0.4, 0.92, -0.13],
        [1454, 0.39, 0.9, -0.08],
        [1490, 0.93, 0.34, -0.16],
        [1514, 0.9, -0.31, -0.23],
        [1548, 0.4, -0.79, -0.4],
        [1694, 0.55, -0.81, -0.16],
      ]);
      back = V(0.71, 0.49, -0.64).lerp(V(-0.85, 0.1, -0.72), lift);
      pole = V(-1.3, -0.55, 0.09).lerp(V(0.065, -1, -0.31), k);
      curl = 0.52 + 0.53 * lift - 0.15 * raised - 0.12 * index;
    } else {
      wrist = interp(f, [
        [0, -0.101, 0.555, -0.304],
        [309, -0.101, 0.555, -0.304],
        [335, -0.125, 0.566, -0.293],
        [374, -0.137, 0.554, -0.336],
        [442, -0.135, 0.552, -0.321],
        [1430, -0.135, 0.552, -0.321],
        [1515, -0.124, 0.541, -0.304],
        [1545, -0.047, 0.573, -0.339],
        [1579, -0.026, 0.627, -0.324],
        [1608, -0.091, 0.605, -0.323],
        [1640, -0.128, 0.553, -0.301],
        [1694, -0.101, 0.555, -0.304],
      ]);
      dir = V(-0.31, -0.92, -0.26).lerp(V(-0.5, -0.83, -0.18), rest);
      back = V(-0.83, 0.21, -0.57);
      pole = V(1.37, -0.59, 0.12).lerp(V(0.91, -0.97, -0.12), reach);
      curl = 0.65 + rest * 0.15;
    }
    let hand = basis(dir.multiplyScalar(s), back);
    if (left) {
      let knuckle = V(-0.063, 0.001, -0.009).applyQuaternion(hand);
      let anchor = P(17).add(V(-0.005, -0.037, -0.079).applyQuaternion(W(17)));
      anchor.z -= 0.008;
      wrist.lerp(anchor.sub(knuckle), support);
    }
    const baseJoint = P(i),
      delta = wrist.clone().sub(baseJoint),
      dist = delta.length();
    if (dist > 0.38)
      wrist
        .copy(baseJoint)
        .addScaledVector(
          delta,
          (0.38 + 0.021 * Math.tanh((dist - 0.38) / 0.021)) / dist,
        );
    solve(i, wrist, pole, s, hand);
    for (let j = 0; j < 4; j++)
      for (let n = 0; n < 3; n++) {
        let ext =
          left && j === 0
            ? hold(664, 702, 741, 770) + hold(1370, 1454, 1505, 1541)
            : 0;
        let angle =
          ([46, 70, 37][n] * curl + [0, 7, 2, 4][j]) * (1 - 0.88 * ext);
        B[i + 3 + 3 * j + n].quaternion.copy(
          R(0, s * (n ? 0 : [4, -6, 1, -2][j]), -s * angle),
        );
      }
    B[i + 15].quaternion.copy(R(13, s * 20, -s * 38));
    B[i + 16].quaternion.copy(R(0, -s * 13, -s * 24));
  }
  for (let j = 135; j <= 175; j += 4) {
    let n = Math.floor((j - 135) / 8),
      s = j % 8 === 7 ? -1 : 1;
    let x = j === 175 ? 87 : [88, 84, 55, 9, -15][n];
    B[j].quaternion.copy(
      R(x + (j < 151 ? -s * 3 : 0), 0, j === 175 ? 0 : s * [0, 5, 8, 7, 6][n]),
    );
    B[j + 3].quaternion.copy(R(j <= 147 || j === 175 ? -91 : -13));
  }
}
module.exports = { frames, baked: true, pose };
