import { createRequire } from "node:module";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { spawnSync } from "node:child_process";
import { FBXLoader } from "three/examples/jsm/loaders/FBXLoader.js";
import { AnimationMixer, Quaternion, PropertyBinding, LoopOnce, Vector3 } from "three";
const require = createRequire(import.meta.url),
  dir = path.dirname(fileURLToPath(import.meta.url));
const [cmd, input, destination] = process.argv.slice(2);
function validate(data, bytes) {
  const { tracks, g, frames } = data;
  const scene = new FBXLoader().parse(Uint8Array.from(bytes).buffer, "");
  const clip = scene.animations[0],
    m = new AnimationMixer(scene);
  if (!clip?.validate() || Math.abs(clip.duration - frames / 60) > 1e-4)
    throw Error("FBX duration or curve error");
  let action = m.clipAction(clip).setLoop(LoopOnce, 1);
  action.clampWhenFinished = true;
  action.play();
  let maxError = 0,
    maxStep = 0,
    maxPos = 0,
    worst = "",
    seam = 0;
  const list = Object.entries(tracks)
    .filter(([n]) => n !== "pos")
    .map(([n, a]) => {
      const name = g.nodes[n].name,
        o = scene.getObjectByName(PropertyBinding.sanitizeNodeName(name));
      if (!o) throw Error("Missing node " + name);
      return { a, o, name, n };
    });
  const hip = list.find((x) => x.n === "1").o;
  for (let j = 0; j <= frames; j++) {
    m.setTime(j / 60);
    maxPos = Math.max(
      maxPos,
      hip.position.distanceTo(new Vector3().fromArray(tracks.pos, j * 3).multiplyScalar(100)),
    );
    for (let { a, o, name } of list) {
      let q = new Quaternion().fromArray(a, j * 4);
      if (!(Math.abs(q.length() - 1) < 1e-5)) throw Error("Invalid rotation " + name);
      maxError = Math.max(maxError, (o.quaternion.clone().normalize().angleTo(q) * 180) / Math.PI);
      if (j === frames)
        seam = Math.max(seam, (q.angleTo(new Quaternion().fromArray(a)) * 180) / Math.PI);
      if (j) {
        let step = (q.angleTo(new Quaternion().fromArray(a, j * 4 - 4)) * 180) / Math.PI;
        if (step > maxStep) {
          maxStep = step;
          worst = name + "@" + j;
        }
      }
    }
  }
  if (!(maxError < 0.1 && maxPos < 0.01))
    throw Error("Roundtrip mismatch " + maxError + " deg / " + maxPos + " cm");
  console.log(
    JSON.stringify({
      frames,
      tracks: clip.tracks.length,
      seconds: +clip.duration.toFixed(3),
      errorDeg: +maxError.toFixed(5),
      maxStepDeg: +maxStep.toFixed(2),
      worst,
      loopGapDeg: +seam.toFixed(3),
      skirt: data.baked,
    }),
  );
}
if (cmd === "sheet") {
  if (!input || !destination || !destination.endsWith(".jpg")) throw Error("sheet video.mp4 sheet.jpg");
  const ff = path.join(dir, "node_modules/@ffmpeg-installer/win32-x64/ffmpeg.exe");
  const run = (args) => spawnSync(ff, args, { encoding: "utf8", windowsHide: true });
  let r = run(["-i", input]),
    match = r.stderr?.match(/Duration: (\d+):(\d+):([\d.]+)/);
  if (!match) throw Error("Unable to read duration");
  let duration = Number(match[1]) * 3600 + Number(match[2]) * 60 + Number(match[3]);
  r = run([
    "-n",
    "-loglevel",
    "error",
    "-i",
    input,
    "-vf",
    "fps=" +
      12 / duration +
      ":start_time=0,scale=320:320:force_original_aspect_ratio=decrease,pad=320:320:(ow-iw)/2:(oh-ih)/2,tile=4x3",
    "-frames:v",
    "1",
    "-q:v",
    "2",
    destination,
  ]);
  if (r.status || !fs.existsSync(destination)) throw Error(r.stderr || "Sheet generation failed");
  console.log({ duration, step: duration / 12, destination });
} else if (cmd === "build") {
  if (!/^[a-zA-Z0-9_-]+$/.test(input || "") || !destination?.toLowerCase().endsWith(".fbx"))
    throw Error("build clip output.fbx");
  const base = path.join(dir, "clips", input);
  const motion = fs.existsSync(base + ".json")
    ? require("./keyframes.cjs")(require(base + ".json"))
    : require(base + ".cjs");
  const data = require("./rig.cjs").sample(motion);
  const bytes = require("./encode.cjs")(data);
  validate(data, bytes);
  if (!fs.existsSync(destination) || !fs.readFileSync(destination).equals(bytes))
    fs.writeFileSync(destination, bytes, { flag: "wx" });
} else
  console.log(
    "node motion.mjs build boredom|nod output.fbx   /   node motion.mjs sheet video.mp4 sheet.jpg",
  );
