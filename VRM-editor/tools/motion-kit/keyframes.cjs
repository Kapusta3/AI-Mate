const { B, index, S, R, Q } = require("./rig.cjs"),
  idle = require("./idle.json");
module.exports = function keyframes({ frames, rotate }) {
  const channels = Object.entries(rotate).map(([name, keys]) => {
    if (!Object.hasOwn(index, name) || !keys.length) throw Error("Unknown or empty channel " + name);
    let prev = -1;
    const points = keys.map((row) => {
      if (
        row.length !== 4 ||
        !row.every(Number.isFinite) ||
        !Number.isInteger(row[0]) ||
        row[0] <= prev ||
        row[0] > frames
      )
        throw Error("Invalid keys for " + name);
      prev = row[0];
      return [prev, R(...row.slice(1))];
    });
    return [index[name], points];
  });
  return {
    frames,
    pose(t) {
      for (let [n, a] of Object.entries(idle))
        if (n === "pos") B[1].position.fromArray(a);
        else B[n].quaternion.fromArray(a);
      for (let [node, keys] of channels) {
        let f = t * 60,
          i = keys.findIndex(([frame]) => frame >= f);
        let q =
          i <= 0
            ? keys.at(i)[1]
            : Q().slerpQuaternions(
                keys[i - 1][1],
                keys[i][1],
                S((f - keys[i - 1][0]) / (keys[i][0] - keys[i - 1][0])),
              );
        B[node].quaternion.multiply(q);
      }
    },
  };
};
