const { B, P, W, V, R, S, index, set, solve } = require("../rig.cjs");
const idle = require("../idle.json");

const frames = 48;
// Horizontal ankle targets from the first frame of assets/animations/idle/Idle.fbx
// retargeted to inka.vrm, with the lateral offset seen in the grounded Idle.
const idleOffset = -0.015;
const stance = [
  [index.leftUpperLeg, index.leftFoot, -1, -0.12024, 0.01141],
  [index.rightUpperLeg, index.rightFoot, 1, 0.02906, 0.01744],
];

function pose(t, depth = 0.038) {
  for (const [node, value] of Object.entries(idle)) {
    if (node === "pos") B[index.hips].position.fromArray(value);
    else B[node].quaternion.fromArray(value);
  }
  const compression = (depth / 0.038) * S((t - 0.21) / 0.21) * (1 - S((t - 0.42) / 0.35));
  const legs = stance.map(([thigh, foot, side, x, z]) =>
    [thigh, foot, side, V(x + idleOffset, P(foot).y, z), W(foot)]);

  B[index.hips].position.y -= 0.005 + 0.038 * compression;
  B[index.hips].position.z += 0.024 * compression;
  B[index.spine].quaternion.multiply(R(-7 * compression));
  for (const [thigh, foot, side, ankle, orientation] of legs) {
    solve(thigh, ankle, V((0.08 + 0.13 * compression) * side, 0, -1), side);
    set(foot, orientation);
  }
}

module.exports = { frames, pose, withDepth: depth => ({ frames, pose: t => pose(t, depth) }) };
