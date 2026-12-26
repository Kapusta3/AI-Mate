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
  feet,
  set,
  S,
  mix,
} = require("../rig.cjs");
const ref = require("./yawn-track.json");
const frames = 430;
function curve(f, keys) {
  let j = keys.findIndex((k) => k[0] >= f);
  if (j <= 0) return keys.at(j).slice(1);
  let a = keys[j - 1],
    b = keys[j],
    p = keys[Math.max(0, j - 2)],
    q = keys[Math.min(j + 1, keys.length - 1)];
  let t = (f - a[0]) / (b[0] - a[0]);
  return a.slice(1).map((_, i) => {
    let k = i + 1;
    return (
      mix(a[k], b[k], S(t)) +
      t *
        (1 - t) *
        (b[0] - a[0]) *
        (((1 - t) * (b[k] - p[k])) / (b[0] - p[0]) -
          (t * (q[k] - a[k])) / (q[0] - a[0]))
    );
  });
}
function vec(f, keys) {
  return V(...curve(f, keys));
}
function pose(time) {
  const f = Math.round(time * 60),
    step = (a, b) => S((f - a) / (b - a)),
    hold = (a, b, c, d) => step(a, b) - step(c, d);
  const up = hold(62, 123, 244, 326),
    stretch = hold(32, 115, 300, 390),
    lift = hold(254, 273, 303, 325),
    extra = hold(169, 201, 207, 249);
  let [pitch, yaw, roll] = curve(f, [
    [0, 0, 0, 0],
    [26, -2, 1, -1],
    [51, -11, 5, -4],
    [71, -12, 14, -13],
    [92, -8, 17, -20],
    [111, -1, -13, -18],
    [132, 9, -65, -3],
    [143, 11, -68, 4],
    [166, 7, -24, 14],
    [178, 9, 15, 12],
    [198, 11, 65, 6],
    [216, 16, 75, 1],
    [230, 17, 60, -4],
    [245, 12, 22, -9],
    [255, 10, -10, -6],
    [270, 13, -57, 8],
    [291, 19, -68, 16],
    [305, 16, -59, 15],
    [325, 12, -33, 7],
    [350, 5, -7, -4],
    [375, -3, 1, -3],
    [405, -1, -2, 2],
    [430, 0, 0, 0],
  ]);
  let [twist, lean, bend] = curve(f, [
    [0, 0, 0, 0],
    [42, 4, -2, -4],
    [79, 19, -5, -5],
    [100, 8, 2, 1],
    [133, -26, 5, 7],
    [150, -28, 3, 7],
    [172, -7, -1, 6],
    [195, 26, -6, 9],
    [224, 32, -10, 11],
    [243, 18, -8, 8],
    [255, -4, 1, 6],
    [270, -30, 10, 8],
    [300, -32, 14, 9],
    [326, -15, 8, 3],
    [365, 1, 0, -2],
    [395, 1, 0, 0],
    [430, 0, 0, 0],
  ]);
  let [hx, hy, hz] = curve(f, [
    [0, 0, 0, 0],
    [50, 0.006, -0.002, 0],
    [83, 0.017, -0.008, 0],
    [110, 0, 0, 0],
    [139, -0.016, -0.009, 0.006],
    [162, -0.008, -0.006, 0.002],
    [195, -0.036, -0.018, 0.005],
    [220, -0.034, -0.01, 0],
    [252, -0.001, -0.003, 0],
    [273, 0.033, -0.006, -0.006],
    [298, 0.04, -0.006, -0.005],
    [324, 0.012, -0.018, 0.01],
    [352, -0.01, -0.01, 0],
    [394, 0, 0, 0],
    [430, 0, 0, 0],
  ]);
  let filtered = 0,
    w = 0;
  for (let d = -5; d <= 5; d++) {
    let row = ref[Math.max(0, Math.min(429, f + d))],
      weight = 6 - Math.abs(d);
    filtered += weight * row[0][0];
    w += weight;
  }
  let headX = filtered / w;
  lean +=
    Math.max(-2.2, Math.min(2.2, (headX + hx * 505 + lean * 2.7) * -0.11)) *
    hold(0, 44, 380, 430);
  B[1].position.set(hx, 0.763 + hy, hz);
  set(1, R(0, twist * 0.42, lift * 2));
  set(2, R(bend * 0.5, twist * 0.69, lean * 0.47));
  set(3, R(bend, twist, lean));
  set(16, R(pitch * 0.56, yaw * 0.66, roll * 0.5));
  set(17, R(pitch, yaw, roll));
  for (let s of [-1, 1]) {
    let left = s < 0,
      i = left ? 59 : 85,
      j = left ? 125 : 129;
    let leg = left ? lift : 0,
      tip = left ? 0 : extra;
    const ankle = feet[left ? 0 : 1]
      .clone()
      .add(
        V(-0.204 * leg, 0.183 * leg + 0.023 * tip, 0.23 * leg + 0.021 * tip),
      );
    solve(j, ankle, V(0.06 * s + 1.72 * leg + 0.23 * tip, 0, -1), s);
    set(j + 2, R(-51 * leg - 13 * tip, -s * 5 + leg * 55, -leg * 28));
  }
  for (let j = 135; j <= 175; j += 4) {
    let k = Math.floor((j - 135) / 8),
      l = j % 8 === 7 || j === 175;
    B[j].quaternion.copy(
      R(
        (l ? lift : extra * 0.24) * (j === 175 ? 15 : [18, 15, 9, 2, 0][k]),
        0,
        l ? lift * 3 : 0,
      ),
    );
  }
  let gather = hold(12, 46, 235, 253),
    reach = hold(72, 122, 309, 380);
  let [sep, y, z, shift, slope] = curve(f, [
    [0, 0.19, -0.379, -0.052, 0, 0],
    [12, 0.171, -0.376, -0.092, 0, 0],
    [26, 0.108, -0.247, -0.216, 0, 0.01],
    [43, 0.049, -0.045, -0.265, 0.002, 0.003],
    [58, 0.051, -0.017, -0.273, 0.004, 0.004],
    [72, 0.07, 0.036, -0.305, 0.01, 0.004],
    [88, 0.073, 0.142, -0.31, 0.02, -0.004],
    [102, 0.073, 0.258, -0.246, 0.029, 0.003],
    [119, 0.072, 0.37, -0.116, 0.02, 0.004],
    [137, 0.072, 0.397, -0.038, -0.014, 0.003],
    [162, 0.072, 0.397, -0.031, -0.032, -0.004],
    [182, 0.072, 0.397, -0.017, 0.005, -0.003],
    [211, 0.072, 0.397, 0.022, 0.048, 0.005],
    [232, 0.072, 0.396, 0.012, 0.075, -0.001],
    [241, 0.096, 0.383, -0.028, 0.079, 0.001],
    [250, 0.14, 0.36, -0.04, 0.032, 0],
    [263, 0.19, 0.32, -0.05, 0, 0],
    [430, 0.19, 0.32, -0.05, 0, 0],
  ]);
  let centre = P(59).add(P(85)).multiplyScalar(0.5);
  for (let s of [-1, 1])
    B[s < 0 ? 58 : 84].quaternion.copy(
      R(
        0,
        s * (19 * gather + reach * 3),
        s *
          (-9 +
            31 * reach +
            14 * hold(85, 129, 244, 268) +
            (s > 0 ? 13 : 0) * hold(245, 268, 306, 341)),
      ),
    );
  centre = P(59).add(P(85)).multiplyScalar(0.5);
  for (let s of [-1, 1]) {
    let left = s < 0,
      i = left ? 59 : 85,
      p = P(i);
    let rot = R(0, twist * 0.7, 0);
    let goal = centre
      .clone()
      .add(
        V(
          s * sep + shift,
          y + s * slope,
          z + s * 0.01 * gather,
        ).applyQuaternion(rot),
      );
    let spread = step(241, 257);
    let [angle, depth] = curve(
      f,
      left
        ? [
            [238, 88, 0],
            [252, 66, -0.12],
            [261, 39, -0.07],
            [274, 7, 0.01],
            [288, -6, 0.12],
            [305, -13, 0.17],
            [324, -18, 0.13],
            [343, -30, 0.11],
            [365, -61, 0.02],
            [386, -68, -0.16],
            [402, -70.4, -0.19],
            [430, -70, -0.18],
          ]
        : [
            [238, 84, 0],
            [253, 57, -0.1],
            [268, 61, -0.12],
            [285, 57, -0.23],
            [310, 47, -0.25],
            [325, 29, -0.23],
            [342, 5, -0.14],
            [353, -12, -0.1],
            [372, -52, -0.05],
            [394, -68.8, -0.16],
            [410, -70.5, -0.18],
            [430, -70, -0.18],
          ],
    );
    let ray = V(
      s * Math.cos(angle * D),
      Math.sin(angle * D),
      depth,
    ).normalize();
    let rest = p.clone().add(V(s * 0.137, -0.365, -0.075));
    goal.y -= 0.022 * hold(24, 43, 69, 87);
    goal.lerp(rest, 1 - step(2, 20));
    goal.lerp(
      p.clone().addScaledVector(ray, 0.402 - 0.008 * step(354, 390)),
      spread,
    );
    goal.lerp(rest, step(400, 426));
    let delta = goal.clone().sub(p),
      dist = delta.length();
    if (dist > 0.396)
      goal
        .copy(p)
        .addScaledVector(
          delta,
          (0.396 + 0.01 * Math.tanh((dist - 0.396) / 0.01)) / dist,
        );
    let pole = V(s * (0.55 + gather), -0.19, 0.9)
      .lerp(V(s, 0.25, 0.23), step(22, 55))
      .lerp(V(s, 0.01, 0.68), step(67, 111))
      .lerp(V(0, 0, 1), step(236, 262));
    pole.lerp(V(s * 0.55, -0.19, 0.9), step(362, 408));
    let dir = vec(f, [
      [0, s * 0.06, -1, -0.07],
      [17, s * 0.03, -0.94, -0.32],
      [30, -s * 0.59, -0.34, -0.81],
      [43, -s * 0.58, 0.79, -0.23],
      [59, -s * 0.6, 0.8, -0.01],
      [75, -s * 0.91, 0.42, 0.03],
      [93, -s, 0.01, 0],
      [149, -s, 0.04, -0.02],
      [233, -s, 0.03, 0],
      [246, -s * 0.8, 0.58, -0.06],
      [257, -s * 0.18, 0.98, -0.05],
    ]).applyQuaternion(rot);
    let back = vec(f, [
      [0, s, -0.15, 0],
      [23, s, -0.15, -0.34],
      [44, 0.25 * s, -0.2, -1],
      [68, 0.13 * s, -0.52, -1],
      [97, 0, -0.8, -0.44],
      [130, 0, -1, 0],
      [231, 0, -1, 0],
      [252, -s, -0.26, 0.1],
    ]).applyQuaternion(rot);
    let extraAngle = curve(
      f,
      left
        ? [
            [250, 30],
            [266, 61],
            [294, 52],
            [312, 43],
            [334, 6],
            [355, 2],
            [385, 0],
            [430, 0],
          ]
        : [
            [250, 29],
            [276, 30],
            [302, 19],
            [330, 6],
            [373, 0],
            [430, 0],
          ],
    )[0];
    let a = (angle + extraAngle) * D;
    dir.lerp(V(s * Math.cos(a), Math.sin(a), depth * 0.44), step(247, 261));
    back
      .lerp(V(-s * Math.sin(a), Math.cos(a), 0.18), step(247, 261))
      .lerp(V(s, -0.15, 0), step(337, 410));
    dir.lerp(V(s * 0.06, -1, -0.07), step(358, 399));
    let hand = basis(dir.multiplyScalar(s), back);
    solve(i, goal, pole, s, hand);
    // Project an independently guided forearm roll onto the wrist axis.
    const fore = P(i + 2)
      .sub(P(i + 1))
      .normalize()
      .multiplyScalar(s);
    let guide = vec(f, [
      [0, s, 0, 0],
      [24, s, 0, 0.2],
      [44, 0.15 * s, -0.6, -0.94],
      [72, 0.18 * s, -0.82, -0.7],
      [95, -s, -0.45, -0.5],
      [121, -s, -0.04, 0],
      [236, -s, 0, 0],
      [270, -s * Math.sin(angle * D), Math.cos(angle * D), 0],
      [390, -s * Math.sin(angle * D), Math.cos(angle * D), 0],
      [430, s, 0, 0],
    ]);
    guide.lerp(
      V(-s * Math.sin(angle * D), Math.cos(angle * D), 0),
      step(232, 263) * (1 - step(388, 430)),
    );
    set(i + 1, basis(fore, guide));
    set(i + 2, hand);
    for (let j = 0; j < 4; j++)
      for (let n = 0; n < 3; n++)
        B[i + 3 + 3 * j + n].quaternion.copy(
          R(
            0,
            s * (n ? 0 : [6, -8, 1, -3][j]) * (1 + 0.4 * stretch),
            -s *
              (13 -
                9 * stretch +
                gather * 8 +
                j * 0.8 +
                hold(60, 103, 230, 246) * (n === 0 ? 2 : 11)),
          ),
        );
    B[i + 15].quaternion.copy(
      R(12 + 12 * gather, s * 9, -s * (18 + 18 * gather)),
    );
  }
}
module.exports = { frames, baked: true, pose };
