const { B, P, R, S, V, basis, feet, mix, set, solve } = require("../rig.cjs");
const { build, at, crouch, head, rightWrist, leftWrist, poseArm, poseSkirt } = require("../nostalgia.cjs");

function pose(t) {
  const step = (a, b) => S((t - a) / (b - a));
  const phase = (a, b, c, d) => step(a, b) - step(c, d);
  const [h] = at(t, crouch);
  const reach = phase(3.64, 4.77, 8.57, 9.18);
  const tucked = phase(9.18, 9.87, 13.42, 13.92);
  const [pitch, yaw, roll] = at(t, head);
  const envelope = phase(0, .85, 14.95, 16.4);
  const rock = u => envelope * (Math.sin(2.51 * u + .5) + .36 * Math.sin(4.1 * u));
  const swayX = rock(t) * .012;
  const inhale = Math.sin(t * 2.03) * envelope;
  const [settle, breath, turn] = at(t, [
    [0,0,0,0], [.65,0,0,0], [1.01,0,0,0], [1.52,-.008,0,-2],
    [1.79,-.014,-.006,-3], [2.14,.005,-.004,1.3], [2.54,0,0,0],
    [3.36,.002,.003,.6], [3.9,-.002,0,0], [4.57,-.006,-.003,2.4],
    [5.74,-.004,.003,4], [6.8,-.003,0,1.2], [7.28,-.007,-.002,0],
    [8.52,-.005,0,-.8], [9.18,.007,.003,-2.3], [9.7,-.003,-.003,-3.6],
    [10.33,-.007,-.005,-3.1], [11.16,-.005,0,-2], [11.78,-.002,.002,0],
    [12.42,-.007,-.004,4], [13.21,-.006,-.001,2.6], [13.45,-.014,-.005,1.6],
    [13.62,-.005,.012,0], [13.92,.008,.003,-1], [14.38,-.005,0,0],
    [14.74,0,0,0], [16.4,0,0,0],
  ]);
  const lean = 44 * h + 15 * reach + 7 * tucked + 265 * breath;
  const sway = phase(1.05, 2.03, 3.75, 4.58) - phase(11.55, 12.47, 13.48, 14.37);
  B[1].position.set(
    .016 * sway + .018 * reach + turn * .0014 + swayX,
    .763 - .490 * h + settle + .002 * inhale,
    .109 * h - .031 * reach + breath - .036 * phase(13.31,13.64,13.81,14.24),
  );
  set(1, R(-15 * h, 2 * sway + rock(t), -2 * sway + rock(t) * 1.3));
  set(2, R(-lean * .64, 5 * sway, -3 * sway));
  set(3, R(-lean + 1.4 * inhale, 8 * sway + 6 * reach + turn + 2.2 * rock(t-.13), -5 * sway - 7 * reach + 2.4 * rock(t-.11)));
  set(16, R(mix(-lean, pitch, .58), yaw * .57, roll * .6));
  set(17, R(pitch * .76 + 2.1 * inhale, yaw * .88 + 3.2 * rock(t-.27), roll * .8 + 3.5 * rock(t-.23)));

  // Progressively delay the rear locks and let the ends fall towards gravity.
  for (const root of [29, 34, 38]) {
    const side = root === 29 ? 0 : root === 34 ? -1 : 1;
    for (let k = 0; k < (side ? 3 : 4); k++) {
      const lag = t - .08 - k * .084 - side * .023;
      const [oldPitch, oldYaw, oldRoll] = at(lag, head);
      const fall = h * [0, 7, 17, 15][k];
      set(root + k, R(
        oldPitch * [.45, .29, .15, .06][k] + fall + 3 * rock(lag),
        oldYaw * (.56 - .1 * k) + 4 * rock(lag-.24),
        oldRoll * .28 + (3 + 2 * k) * rock(lag) - side * h * (3 + k),
      ));
    }
  }

  for (const [s, arm, thigh, wrist] of [[-1, 59, 125, leftWrist], [1, 85, 129, rightWrist]]) {
    const foot = feet[(s + 1) / 2].clone();
    foot.x -= s * .012;
    solve(thigh, foot, V(s * .035, 0, -1), s);
    set(thigh + 2, R(0, -s * 4));

    const fold = s < 0
      ? phase(.56, 1.57, 13.48, 14.71)
      : phase(.74, 1.60, 14.02, 14.77) * (1 - phase(3.64, 4.77, 8.38, 9.23));
    B[arm - 1].quaternion.copy(R(0, s * (7 + 20 * fold), s * mix(-8, -2, h)));
    const point = s > 0 ? phase(4.21, 4.78, 8.49, 8.96) : 0;
    const goal = V(...at(t, wrist));
    goal.y += .025 * point + .42 * settle * fold + .15 * breath * fold;
    goal.z -= .017 * fold;
    goal.x *= 1 - (s < 0 ? .23 : .12) * fold;
    if (s < 0) goal.y -= .012 * fold;
    if (s > 0) goal.y -= .012 * tucked;
    const across = phase(.72, 1.12, 14.06, 14.65);
    const folded = phase(1.13, 1.69, 13.41, 13.96);
    goal.x += swayX * (1 - point);
    goal.z -= .04 * across;
    if (s > 0) {
      goal.z -= .043 * phase(.69,.98,1.14,1.49) + .032 * phase(8.44,8.85,9.12,9.47) + .076 * across * (1 - point);
      goal.y += .067 * phase(.65, .95, 1.15, 1.48) + .038 * across * (1 - point);
      goal.x += .048 * fold;
      goal.z += .008 * point;
    } else {
      goal.x -= (.045 + .069 * reach) * folded;
      goal.y += .046 * folded;
      goal.x -= .025 * phase(8.5,8.85,9.13,9.55) + .042 * phase(13.45,13.88,14.18,14.52);
      goal.z += .027 * folded;
    }
    const shoulder = P(arm);
    const ray = goal.clone().sub(shoulder);
    // Keep a little elbow flex even at the limit of reach.
    const distance = ray.length();
    const softLimit = .390 - (s < 0 ? .022 * phase(13.35, 13.65, 14.17, 14.72) : 0);
    if (distance > softLimit) {
      goal.copy(shoulder).add(ray.setLength(softLimit + .013 * Math.tanh((distance - softLimit) / .013)));
    }
    // Let the fingers hang from the wrist while each forearm settles on the knees.
    const orient = s < 0
      ? at(t, [[0,0], [.62,0], [1.05,29], [1.48,62], [1.86,48],
          [3.7,47], [5.23,43], [8.69,47], [9.4,35], [10,27], [13.41,27],
          [13.72,10], [14.2,-4], [14.69,0]])[0]
      : at(t, [[0,0], [.67,0], [1.05,31], [1.51,78], [1.86,76],
          [3.55,75], [4.06,54], [4.65,5], [5.24,-3], [6.1,-8],
          [7.2,0], [8.43,2], [8.72,16], [9.04,65], [9.28,85],
          [9.55,71], [10.0,66], [13.63,66], [14.1,43], [14.8,0]])[0];
    const wristArc = orient * Math.PI / 180;
    const fingers = V(-s * Math.sin(wristArc), -Math.cos(wristArc), -.14 - .15 * point);
    const palm = V(s, .1, .02).lerp(
      V(s * .32, .82, -.44), phase(.69, 1.53, 13.62, 14.66),
    );
    palm.lerp(V(.83, .06, -.46), point * .8);
    const hand = basis(fingers.multiplyScalar(s), palm);
    const pole = V(s * .29, -.14, .91).lerp(V(s * .82, -.46, -.86), fold);
    pole.lerp(V(s * 1.2, .08, -.45), across * (s < 0 ? .8 : .66));
    pole.lerp(V(1, .2, -.24), s > 0 ? reach : 0);
    poseArm(arm, goal, pole, s, hand, fold, point);
  }

  poseSkirt(t, h);
}

module.exports = build("rework", pose);
