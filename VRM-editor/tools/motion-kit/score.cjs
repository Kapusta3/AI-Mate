// Front-view diagnostic for the supplied Boredom reference only.
const { B, P, V, W, sample } = require("./rig.cjs"),
  data = require("./clips/fine.json");
const { tracks, frames } = sample(require("./clips/" + process.argv[2] + ".cjs"));
if (frames !== 695) throw Error("Requires the Boredom timeline");
function proj(a) {
  return [-a.x, a.y + 0.095 * a.z];
}

let metrics = [];
for (let f = 0; f < 695; f++) {
  for (let i in tracks) if (i !== "pos") B[i].quaternion.fromArray(tracks[i], f * 4);
  B[1].position.fromArray(tracks.pos, f * 3);
  let top = proj(P(17).add(V(0, 0.162, 0).applyQuaternion(W(17)))),
    eye = proj(P(17).add(V(0, 0.04, -0.074).applyQuaternion(W(17)))),
    foot = proj(P(127).add(V(0, -0.077, -0.055))),
    hands = [68, 94].map((i) => proj(P(i))),
    sample = data[f],
    H = top[1] - foot[1];
  let o = [H, top[0], ...hands.flatMap(([x, y]) => [x, top[1] - y]), eye[0], top[1] - eye[1], P(127).y];
  metrics.push(o);
}
let ref = data,
  a = metrics,
  res = [[], [], []];
for (let i = 0; i < 695; i++) {
  let r = ref[i],
    v = a[i];
  if (i >= 120 && i <= 535) {
    let scale = (r.foot[5] - r.head[4]) / v[0];
    res[0].push(Math.abs(v[1] * scale - (r.head[0] + 4)));
    for (let j of [0, 1]) {
      let hand = r.hands[1 - j];
      res[1].push(
        Math.hypot(v[2 + 2 * j] * scale - hand[0], v[3 + 2 * j] * scale - (hand[1] - r.head[4])),
      );
    }
  }
  if ((i >= 74 && i <= 120) || (i >= 534 && i <= 589))
    res[2].push(Math.abs((v[0] - 0.747) / 0.527 - (r.foot[5] - r.head[4] - 398) / 251));
}
const [headPx, handsPx, transition] = res.map((a) => a.reduce((x, y) => x + y, 0) / a.length);
console.log({ headPx, handsPx, transition });
