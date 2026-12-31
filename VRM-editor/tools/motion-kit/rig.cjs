const { g } = require("./base.cjs"),
  T = require("three"),
  V = (...a) => new T.Vector3(...a),
  Q = () => new T.Quaternion(),
  D = Math.PI / 180,
  R = (x = 0, y = 0, z = 0) => Q().setFromEuler(new T.Euler(x * D, y * D, z * D, "YXZ")),
  B = g.nodes.map((a) => {
    let b = new T.Object3D();
    b.position.fromArray(a.translation || [0, 0, 0]);
    return b;
  });
g.nodes.forEach((a, i) => a.children?.forEach((j) => B[i].add(B[j])));
let P = (i) => B[i].getWorldPosition(V()),
  W = (i) => B[i].getWorldQuaternion(Q()),
  set = (i, q) => B[i].quaternion.copy(B[i].parent.getWorldQuaternion(Q()).invert().multiply(q)),
  S = (x) => ((x = Math.max(0, Math.min(1, x))), x * x * (3 - 2 * x)),
  mix = (a, b, t) => a + (b - a) * t;
function basis(x, y) {
  x.normalize();
  let z = x.clone().cross(y).normalize();
  return Q().setFromRotationMatrix(new T.Matrix4().makeBasis(x, z.clone().cross(x), z));
}
function solve(i, end, pole, s, hand) {
  let a = B[i + 1].position.length(),
    b = B[i + 2].position.length(),
    v = end.clone().sub(P(i)),
    l = Math.min(a + b - 0.00001, v.length()),
    u = v.normalize(),
    d = (l * l + a * a - b * b) / (2 * l),
    m = pole
      .addScaledVector(u, -pole.dot(u))
      .normalize()
      .multiplyScalar(Math.sqrt(a * a - d * d))
      .addScaledVector(u, d),
    f = u.clone().multiplyScalar(l).sub(m);
  if (!hand) {
    for (let [j, r] of [
      [i, m],
      [i + 1, f],
    ])
      set(j, Q().setFromUnitVectors(B[j + 1].position.clone().normalize(), r.normalize()));
    set(i + 2, R(0, -s * 6));
    return;
  }
  let axis = m.clone().cross(f).normalize().multiplyScalar(s);
  set(i, basis(m.multiplyScalar(s), axis));
  let rot = basis(f.multiplyScalar(s), axis),
    twist = basis(f, V(0, 1, 0).applyQuaternion(hand));
  set(i + 1, rot.slerp(twist, 0.55));
  set(i + 2, hand);
}
const feet = [P(127), P(131)];
const bones = g.extensions.VRM.humanoid.humanBones;
const index = Object.fromEntries(bones.map(({ bone, node }) => [bone, node]));

function forEachFrame(frames, visit) {
  if (!Number.isInteger(frames) || frames < 1 || frames > 18000) throw Error("Expected 1..18000 frames");
  for (let f = 0; f <= frames; f++) {
    for (let i = 0; i < B.length; i++) {
      B[i].quaternion.identity();
      B[i].position.fromArray(g.nodes[i].translation || [0, 0, 0]);
    }
    visit(f / 60);
  }
}

function sample({ frames, pose, baked = false, hair = [] }) {
  const tracks = {};
  const nodes = bones.map(b => b.node).concat(hair);
  if (baked) for (let i = 135; i < 179; i++) nodes.push(i);
  forEachFrame(frames, time => {
    pose(time);
    for (const i of nodes) {
      let a = (tracks[i] ??= []),
        q = B[i].quaternion.toArray();
      if (a.length && q.reduce((r, x, j) => r + x * a[a.length - 4 + j], 0) < 0) q = q.map((x) => -x);
      a.push(...q);
    }
    (tracks.pos ??= []).push(...B[1].position.toArray());
  });
  return { tracks, bones, g, T, frames, baked, hair };
}
module.exports = { T, V, Q, D, R, B, P, W, set, S, mix, basis, solve, feet, index, forEachFrame, sample };
