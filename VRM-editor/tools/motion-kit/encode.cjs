module.exports = function encode({ tracks, T, fs, g, bones, frames, baked, hair = [] }) {
  const count = frames + 1;
  const names = { hips: "Hips", spine: "Spine", chest: "Spine1", neck: "Neck", head: "Head" };
  for (let { node, bone } of bones) {
    let m = bone.match(/^(left|right)(.+)$/),
      n = names[bone];
    if (m) {
      let part = m[2],
        f = part.match(/^(Thumb|Index|Middle|Ring|Little)(Proximal|Intermediate|Distal)$/);
      let limb = f
        ? "Hand" +
          (f[1] === "Little" ? "Pinky" : f[1]) +
          { Proximal: 1, Intermediate: 2, Distal: 3 }[f[2]]
        : { UpperLeg: "UpLeg", LowerLeg: "Leg", Toes: "ToeBase", UpperArm: "Arm", LowerArm: "ForeArm" }[
            part
          ] || part;
      n = (m[1] === "left" ? "Left" : "Right") + limb;
    }
    if (n) g.nodes[node].name = "mixamorig:" + n;
  }
  for (const i of hair) g.nodes[i].name = "AIMateHair_" + g.nodes[i].name;
  for (let node of g.nodes)
    if (node.translation) node.translation = node.translation.map((v, j) => (j === 1 ? v : -v));
  for (let [n, a] of Object.entries(tracks))
    tracks[n] = a.map((v, j) => ([0, 2].includes(j % (n === "pos" ? 3 : 4)) ? -v : v));

  const b = Buffer.alloc(300000 + count * (3800 + hair.length * 36));
  let p = 0;
  function str(x) {
    p += b.write(x, p, "latin1");
  }
  function int(x) {
    b.writeInt32LE(x, p);
    p += 4;
  }
  function long(x) {
    b.writeBigInt64LE(BigInt(x), p);
    p += 8;
  }
  function prop(x) {
    if (typeof x === "string") {
      str("S");
      int(x.length);
      str(x);
    } else if (typeof x === "bigint") {
      str("L");
      long(x);
    } else if (typeof x === "number") {
      str("I");
      int(x);
    } else if (x.d !== undefined) {
      str("D");
      b.writeDoubleLE(x.d, p);
      p += 8;
    } else {
      let [t, a] = x;
      str(t);
      int(a.length);
      int(0);
      int(a.length * (t === "l" ? 8 : 4));
      for (let v of a)
        if (t === "l") long(v);
        else if (t === "i") int(v);
        else {
          b.writeFloatLE(v, p);
          p += 4;
        }
    }
  }
  function N(k, a = [], fn) {
    let start = p;
    p += 12;
    b[p++] = k.length;
    str(k);
    let q = p;
    a.forEach(prop);
    b.writeInt32LE(a.length, start + 4);
    b.writeInt32LE(p - q, start + 8);
    if (fn) {
      fn();
      p += 13;
    }
    b.writeInt32LE(p, start);
  }
  let D = (d) => ({ d }),
    L = BigInt,
    P = (k, t, ...v) =>
      N("P", [k, t, t.startsWith("Lcl") ? "" : t, t.startsWith("Lcl") ? "A" : "", ...v]),
    C = [],
    link = (a, b, key) => C.push(key ? ["OP", L(a), L(b), key] : ["OO", L(a), L(b)]),
    name = (n, t) => n + "\0\x01" + t;
  let times = Array.from({ length: count }, (_, i) => Math.round((i * 46186158000) / 60)),
    stop = L(times.at(-1)),
    ids = [0, ...bones.map((x) => x.node), ...(hair.length ? [24, ...hair] : []), ...Array.from({ length: baked ? 45 : 0 }, (_, i) => 134 + i)];
  str("Kaydara FBX Binary  \0\x1a\0");
  int(7400);
  N("FBXHeaderExtension", [], () => {
    N("FBXHeaderVersion", [1003]);
    N("FBXVersion", [7400]);
    N("Creator", ["Motion Study"]);
  });
  N("GlobalSettings", [], () => {
    N("Version", [1000]);
    N("Properties70", [], () => {
      for (let [k, v] of Object.entries({
        UpAxis: 1,
        UpAxisSign: 1,
        FrontAxis: 2,
        FrontAxisSign: -1,
        CoordAxis: 0,
        CoordAxisSign: 1,
      }))
        P(k, "int", v);
      P("UnitScaleFactor", "double", D(1));
      P("TimeMode", "enum", 3);
      P("TimeSpanStart", "KTime", 0n);
      P("TimeSpanStop", "KTime", stop);
    });
  });
  let id = 2000;
  N("Objects", [], () => {
    N("AnimationStack", [900n, name(baked ? "AIMate.BakedSkirt" : "mixamo.com", "AnimStack"), ""], () =>
      N("Properties70", [], () => {
        for (let k of ["Local", "Reference"]) {
          P(k + "Start", "KTime", 0n);
          P(k + "Stop", "KTime", stop);
        }
      }),
    );
    N("AnimationLayer", [901n, name("BaseLayer", "AnimLayer"), ""], () => N("Version", [100]));
    link(901, 900);
    for (let i of ids) {
      let node = g.nodes[i],
        parent = g.nodes.findIndex((a) => a.children?.includes(i)),
        pos = (node.translation || [0, 0, 0]).map((x) => x * 100),
        mid = i + 100;
      N("Model", [L(mid), name(node.name, "Model"), i ? "LimbNode" : "Null"], () => {
        N("Version", [232]);
        N("Properties70", [], () => {
          P("Lcl Translation", "Lcl Translation", ...pos.map(D));
          P("Lcl Rotation", "Lcl Rotation", D(0), D(0), D(0));
          P("Lcl Scaling", "Lcl Scaling", D(1), D(1), D(1));
          P("RotationOrder", "enum", 0);
          P("InheritType", "enum", 1);
        });
      });
      link(mid, i ? 100 + parent : 0);
      if (i) {
        N("NodeAttribute", [L(500 + i), name(node.name, "NodeAttribute"), "LimbNode"], () =>
          N("TypeFlags", ["Skeleton"]),
        );
        link(500 + i, mid);
      }
      for (let mode of i === 1 ? ["R", "T"] : ["R"]) {
        let rot = mode === "R",
          a = tracks[rot ? i : "pos"];
        if (!a || (i < 135 && rot && a.every((x, j) => Math.abs(x - (j % 4 === 3 ? 1 : 0)) < 1e-7)))
          continue;
        let cn = id++,
          values = [[], [], []],
          prev = [0, 0, 0];
        for (let j = 0; j < count; j++) {
          let v = rot
            ? new T.Euler()
                .setFromQuaternion(new T.Quaternion().fromArray(a, j * 4), "ZYX")
                .toArray()
                .slice(0, 3)
                .map((x) => (x * 180) / Math.PI)
            : a.slice(j * 3, j * 3 + 3).map((x) => x * 100);
          if (rot) {
            let options = [v, [v[0] + 180, 180 - v[1], v[2] + 180]].map((u) =>
                u.map((x, k) => x + 360 * Math.round((prev[k] - x) / 360)),
              ),
              dist = (u) => Math.hypot(...u.map((x, k) => x - prev[k]));
            v = options.sort((a, b) => dist(a) - dist(b))[0];
            prev = v;
          }
          v.forEach((x, k) => values[k].push(x));
        }
        N("AnimationCurveNode", [L(cn), name(mode, "AnimCurveNode"), ""], () =>
          N("Properties70", [], () => {
            for (let k of "XYZ") N("P", ["d|" + k, "Number", "", "A", D(0)]);
          }),
        );
        link(cn, 901);
        link(cn, mid, rot ? "Lcl Rotation" : "Lcl Translation");
        values.forEach((v, k) => {
          let cid = id++;
          N("AnimationCurve", [L(cid), name("", "AnimCurve"), ""], () => {
            N("Default", [D(v[0])]);
            N("KeyVer", [4008]);
            N("KeyTime", [["l", times]]);
            N("KeyValueFloat", [["f", v]]);
            N("KeyAttrFlags", [["i", [4]]]);
            N("KeyAttrDataFloat", [["f", [0, 0, 0, 0]]]);
            N("KeyAttrRefCount", [["i", [count]]]);
          });
          link(cid, cn, "d|" + "XYZ"[k]);
        });
      }
    }
  });
  N("Connections", [], () => C.forEach((c) => N("C", c)));
  p += 13;
  function magic(x) {
    Buffer.from(x, "hex").copy(b, p);
    p += 16;
  }
  magic("fabcab09d0c8d466b176fb831cf7267e");
  p += 16 - (p % 16);
  int(0);
  int(7400);
  p += 120;
  magic("f85a8c6adef5d97eece90ce3758f290b");
  return b.subarray(0, p);
};
