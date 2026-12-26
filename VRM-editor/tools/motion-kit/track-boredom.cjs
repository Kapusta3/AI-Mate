const fs = require("fs"),
  ff = require("child_process").spawn(
    require("path").join(__dirname, "node_modules/@ffmpeg-installer/win32-x64/ffmpeg.exe"),
    [
      "-loglevel",
      "error",
      "-i",
      process.argv[2],
      "-vf",
      "crop=400:800:402:180",
      "-pix_fmt",
      "rgb24",
      "-f",
      "rawvideo",
      "-",
    ],
    { windowsHide: true },
  );
let data = Buffer.alloc(960000),
  off = 0,
  out = [];
ff.stdout.on("data", (b) => {
  let i = 0;
  while (i < b.length) {
    let n = b.copy(data, off, i, i + data.length - off);
    off += n;
    i += n;
    if (off === data.length) {
      processFrame(data);
      off = 0;
    }
  }
});
ff.stderr.pipe(process.stderr);
ff.on("close", (code) => {
  if (code || out.length !== 695) throw Error("Expected the original Boredom video");
  fs.writeFileSync(process.argv[3], JSON.stringify(out), { flag: "wx" });
});
function stats(a) {
  if (!a.length) return null;
  let n = a.length,
    sx = 0,
    sy = 0;
  for (let i of a) {
    sx += i % 400;
    sy += Math.floor(i / 400);
  }
  let ys = a.map((i) => Math.floor(i / 400)).sort((a, b) => a - b),
    xs = a.map((i) => i % 400).sort((a, b) => a - b);
  return [
    sx / n - 200,
    sy / n + 180,
    xs[Math.floor(n * 0.03)] - 200,
    xs[Math.floor(n * 0.97)] - 200,
    ys[Math.floor(n * 0.03)] + 180,
    ys[Math.floor(n * 0.97)] + 180,
    n,
  ].map((x) => Math.round(x * 10) / 10);
}
function processFrame(b) {
  let hair = [],
    eye = [],
    feet = [],
    skin = [],
    row = new Uint16Array(800);
  for (let i = 0, j = 0; i < 320000; i++, j += 3) {
    let x = (i % 400) - 200,
      y = Math.floor(i / 400),
      r = b[j],
      g = b[j + 1],
      z = b[j + 2];
    if (y < 310 && g - r > 24 && z - r > 28 && g > 90) {
      hair.push(i);
      row[y]++;
    }
    if (y < 300 && z - g > 36 && z > 130 && r < 110) eye.push(i);
    if (y > 435 && Math.abs(x) < 105 && r < 95 && g < 82 && z < 88) feet.push(i);
    if (r - g > 14 && r > 179 && g > 120 && z < r - 4) skin.push(i);
  }
  let top = row.findIndex((n) => n > 22);
  let head = stats(hair.filter((i) => i < 400 * (top + 73) && i >= top * 400)),
    foot = stats(feet);
  let split = foot[5] - 178;
  out.push({
    head,
    eye: stats(
      eye.filter((i) => i > 400 * (top + 50) && i < 400 * (top + 104) && Math.abs((i % 400) - 200) < 58),
    ),
    foot,
    knee: stats(skin.filter((i) => Math.floor(i / 400) + 180 > split && Math.abs((i % 400) - 200) < 89)),
    hands: [-1, 1].map((s) =>
      stats(
        skin.filter((i) => {
          let x = ((i % 400) - 200) * s,
            y = Math.floor(i / 400);
          return x > 31 && y > top + 24 && y + 180 < Math.min(split - 8, top + 180 + 149);
        }),
      ),
    ),
  });
}
