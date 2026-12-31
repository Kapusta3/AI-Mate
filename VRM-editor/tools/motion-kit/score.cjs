// Front-view diagnostic for the supplied Boredom reference only.
const { B, P, V, W, sample } = require("./rig.cjs"),
  data = require("./clips/fine.json");
const { tracks, frames } = sample(require("./clips/" + process.argv[2] + ".cjs"));
if (frames !== 695) throw Error("Requires the Boredom timeline");
function proj(a) {
  return [-a.x, a.y + 0.095 * a.z];
}

const res = [[], [], []];
for (let f = 74; f <= 589; f++) {
  for (let i in tracks) if (i !== "pos") B[i].quaternion.fromArray(tracks[i], f * 4);
  B[1].position.fromArray(tracks.pos, f * 3);
  let top = proj(P(17).add(V(0, 0.162, 0).applyQuaternion(W(17)))),
    foot = proj(P(127).add(V(0, -0.077, -0.055))),
    hands = [68, 94].map((i) => proj(P(i))),
    height = top[1] - foot[1];
  const r = data[f];
  if (f >= 120 && f <= 535) {
    let scale = (r.foot[5] - r.head[4]) / height;
    res[0].push(Math.abs(top[0] * scale - (r.head[0] + 4)));
    for (let j of [0, 1]) {
      let hand = r.hands[1 - j];
      res[1].push(
        Math.hypot(hands[j][0] * scale - hand[0], (top[1] - hands[j][1]) * scale - (hand[1] - r.head[4])),
      );
    }
  }
  if (f <= 120 || f >= 534)
    res[2].push(Math.abs((height - 0.747) / 0.527 - (r.foot[5] - r.head[4] - 398) / 251));
}
const [headPx, handsPx, transition] = res.map((a) => a.reduce((x, y) => x + y, 0) / a.length);
console.log({ headPx, handsPx, transition });
