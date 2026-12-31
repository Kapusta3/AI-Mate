const { B, P, Q, R, S, V, W, forEachFrame, basis, feet, mix, set, solve } = require("./rig.cjs");
const frames = 984;

function at(t, keys) {
  const end = keys.findIndex(([time]) => time >= t);
  if (end === -1) return keys.at(-1).slice(1);
  if (end === 0) return keys[0].slice(1);
  const a = keys[end - 1], b = keys[end];
  const p = keys[Math.max(0, end - 2)], q = keys[Math.min(end + 1, keys.length - 1)];
  const dt = b[0] - a[0], u = (t - a[0]) / dt;
  return a.slice(1).map((value, j) => {
    const k = j + 1;
    const before = (value - p[k]) / (a[0] - p[0] || 1);
    const middle = (b[k] - value) / dt;
    const after = (q[k] - b[k]) / (q[0] - b[0] || 1);
    const tangent = (x, y) => x * y > 0 ? 2 * x * y / (x + y) : 0;
    return mix(value, b[k], S(u)) +
      dt * u * (1 - u) * ((1 - u) * tangent(before, middle) - u * tangent(middle, after));
  });
}

const crouch = [
  [0, 0], [0.55, 0], [0.79, 0.06], [1.01, 0.24], [1.25, 0.53],
  [1.49, 0.8], [1.72, 0.96], [1.94, 1], [13.43, 1],
  [13.56, 0.92], [13.76, 0.58], [14.03, 0.24], [14.29, 0.04], [14.55, 0],
];
const head = [
  [0, 0, 0, 0], [0.55, 0, 0, 0], [0.9, -5, -2, -3],
  [1.29, -7, -9, -11], [1.62, -16, -24, -16], [1.98, -48, -32, -14],
  [2.28, -53, -31, -10], [3.45, -52, -30, -10], [3.8, -54, -24, -7],
  [4.23, -61, -2, 0], [4.82, -65, 16, 5], [5.4, -67, 25, 5],
  [6.15, -68, 23, 3], [6.83, -65, 6, 0], [7.6, -63, 1, 0],
  [8.52, -62, -5, -2], [9.07, -53, -24, -9], [9.47, -58, -37, -15],
  [9.9, -73, -52, -23], [10.47, -76, -53, -25], [11.14, -75, -45, -21],
  [11.48, -73, -23, -12], [11.75, -74, 4, 0], [12.13, -75, 43, 17],
  [12.49, -77, 52, 23], [13.18, -76, 50, 23], [13.53, -58, 38, 17],
  [13.84, -27, 21, 12], [14.23, -7, 7, 6], [14.62, 0, 0, 0],
];
const rightWrist = [
  [0, .185, .653, -.043], [.65, .185, .653, -.043],
  [.83, .154, .624, -.097], [1.02, .014, .541, -.204],
  [1.24, -.087, .472, -.195], [1.47, -.163, .443, -.148],
  [1.74, -.171, .417, -.144], [2, -.170, .398, -.147],
  [3.45, -.170, .398, -.147], [3.75, -.140, .375, -.168],
  [4, -.067, .313, -.199], [4.24, .025, .226, -.216],
  [4.49, .086, .143, -.221], [4.77, .135, .111, -.225],
  [5.09, .173, .093, -.216], [5.43, .218, .103, -.199],
  [5.78, .246, .109, -.175], [6.10, .248, .103, -.164],
  [6.48, .235, .098, -.175], [6.85, .196, .090, -.204],
  [7.2, .147, .084, -.227], [7.62, .129, .093, -.236],
  [8.10, .125, .094, -.230], [8.48, .113, .103, -.215],
  [8.72, .071, .153, -.212], [8.88, -.008, .238, -.216],
  [9.05, -.104, .369, -.196], [9.22, -.105, .448, -.168],
  [9.51, -.094, .447, -.171], [9.94, -.062, .421, -.182],
  [10.54, -.062, .420, -.181], [11.43, -.064, .421, -.180],
  [12.23, -.065, .420, -.181], [13.43, -.063, .421, -.179],
  [13.71, -.075, .512, -.190], [14.02, -.039, .610, -.168],
  [14.26, .059, .639, -.151], [14.55, .168, .650, -.060], [14.86, .185, .653, -.043],
];
const leftWrist = [
  [0, -.185, .653, -.043], [.54, -.185, .653, -.043],
  [.76, -.143, .630, -.104], [1.00, -.043, .566, -.184],
  [1.24, .045, .462, -.198], [1.50, .141, .416, -.154],
  [1.77, .153, .384, -.148], [2.03, .154, .379, -.148],
  [3.72, .154, .379, -.148], [4.60, .151, .373, -.148],
  [6.33, .152, .373, -.147], [8.76, .150, .373, -.149],
  [9.20, .121, .385, -.162], [9.76, .100, .384, -.173],
  [13.43, .102, .384, -.173], [13.68, -.018, .425, -.207],
  [13.93, -.054, .469, -.216], [14.15, -.082, .535, -.181],
  [14.45, -.155, .631, -.086], [14.77, -.185, .653, -.043],
];

function pose(t) {
  const step = (a, b) => S((t - a) / (b - a));
  const phase = (a, b, c, d) => step(a, b) - step(c, d);
  const [h] = at(t, crouch);
  const reach = phase(3.64, 4.77, 8.57, 9.18);
  const tucked = phase(9.18, 9.87, 13.42, 13.92);
  const [pitch, yaw, roll] = at(t, head);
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
  const offset = time => at(time, [
    [0,0],[.51,-.1],[1.3,.28],[1.9,-.35],[2.65,.55],[3.56,-.12],
    [4.42,.25],[5.61,.78],[6.3,.49],[7.54,-.58],[8.29,-.45],
    [9.18,.51],[9.83,.24],[10.63,-.52],[11.28,-.38],[12.35,.67],
    [13.26,.11],[13.62,-.48],[14.5,.32],[15.27,-.11],[16.4,0],
  ])[0];
  const weight = offset(t);
  const air = Math.sin(1.71*t + .34*Math.sin(1.31*t))*phase(0,.8,15.2,16.4);
  const lean = 46 * h + 19 * reach + 11 * tucked + 265 * breath;
  const sway = phase(1.05, 2.03, 3.75, 4.58) - phase(11.55, 12.47, 13.48, 14.37);
  B[1].position.set(
    .016 * sway + .018 * reach + turn * .0014 + weight*.009,
    .763 - .490 * h + settle + .0013*air,
    .105 * h - .047 * reach - .027 * tucked + breath - .036 * phase(13.31,13.64,13.81,14.24),
  );
  set(1, R(-15 * h, 2 * sway, -2 * sway));
  set(2, R(-lean * .64, 5 * sway, -3 * sway));
  set(3, R(-lean + air, 8 * sway + 6 * reach + turn + 1.8*offset(Math.max(0,t-.1))*phase(0,.35,16,16.4), -5 * sway - 7 * reach + 1.7*weight));
  set(16, R(mix(-lean, pitch, .58), yaw * .57, roll * .6));
  set(17, R(pitch * .88 + 1.25*air, yaw + 2.4*offset(Math.max(0,t-.2))*phase(0,.35,16,16.4), roll * .76 + 2.8*offset(Math.max(0,t-.26))*phase(0,.35,16,16.4)));
  // Progressively delay the rear locks and let the ends fall towards gravity.
  for (const root of [29, 34, 38]) {
    const side = root === 29 ? 0 : root === 34 ? -1 : 1;
    for (let k = 0; k < (side ? 3 : 4); k++) {
      const lag = t - .08 - k * .084 - side * .023;
      const [oldPitch, oldYaw, oldRoll] = at(lag, head);
      const fall = h * [0, 4, 12, 14][k] + (oldPitch - pitch)*.18;
      set(root + k, R(
        oldPitch * [.57, .38, .21, .08][k] + fall + 3 * offset(lag)*phase(0,.6,15.7,16.4),
        oldYaw * (.61 - .13 * k) + 4 * offset(lag-.24)*phase(0,.6,15.7,16.4),
        oldRoll * .28 + (3 + 2 * k) * offset(lag)*phase(0,.6,15.7,16.4) - side * h * (3 + k),
      ));
    }
  }

  for (const [s, arm, thigh, wrist] of [[-1, 59, 125, leftWrist], [1, 85, 129, rightWrist]]) {
    const foot = feet[(s + 1) / 2].clone();
    foot.x -= s * .012;
    solve(thigh, foot, V(s * (.035 - .072 * h - .017 * reach), 0, -1), s);
    set(thigh + 2, R(0, -s * 4));

    const fold = s < 0
      ? phase(.56, 1.57, 13.48, 14.71)
      : phase(.74, 1.60, 14.02, 14.77) * (1 - phase(3.64, 4.77, 8.38, 9.23));
    B[arm - 1].quaternion.copy(R(0, s * (7 + 20 * fold), s * mix(-8, -2, h) - (s > 0 ? 24 * reach : 0)));
    const point = s > 0 ? phase(4.21, 4.78, 8.49, 8.96) : 0;
    const goal = V(...at(t, wrist));
    goal.y += .025 * point + .42 * settle * fold + .15 * breath * fold;
    goal.z -= .017 * fold;
    goal.x *= 1 - (s < 0 ? .23 : .12) * fold;
    if (s < 0) goal.y -= .012 * fold;
    if (s > 0) goal.y -= .012 * tucked;
    const cross = phase(.7,1.05,13.89,14.56);
    if (s > 0) {
      goal.z -= .029 * phase(13.6,13.93,14.18,14.52) + .023 * phase(.78,1.02,1.15,1.48) + .058 * cross * (1-point) + .043 * phase(.78,1.02,1.23,1.5);
      goal.y += .021 * fold + .073 * phase(.7,1.02,1.25,1.54);
      goal.x += .009 * fold + .058 * phase(.78,1.04,1.19,1.45) + .038 * point;
      goal.z -= .035 * phase(8.43,8.82,9.12,9.44);
    } else {
      goal.x -= .052 * phase(1.13,1.76,13.43,13.87) + .046 * phase(3.12,3.65,9.33,9.8) + .03 * phase(13.45,13.85,14.12,14.41);
      goal.y += .028 * fold + .012 * phase(3.05,3.5,9.4,9.72) - .042 * phase(4.4,5,8.35,8.75);
      goal.z -= .011 * cross + .024 * phase(.72,.93,1.04,1.26) + .024 * phase(4.35,5,8.35,8.7) + .047 * phase(13.45,13.80,14.01,14.45);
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
    pole.lerp(V(.83, .06, -.31), s > 0 ? reach : 0);
    poseArm(arm, goal, pole, s, hand, fold, point);
  }

  poseSkirt(t, h);
}

function solveArm(arm, goal, pole, s, hand) {
  solve(arm, goal, pole, s, hand);
  // Match the sleeve roll to the elbow bend, independently of wrist flexion.
  const upper = P(arm + 1).sub(P(arm)).normalize();
  const fore = P(arm + 2).sub(P(arm + 1)).normalize();
  const hinge = upper.clone().cross(fore).multiplyScalar(s).normalize();
  set(arm + 1, basis(fore.multiplyScalar(s), hinge));
  set(arm + 2, hand);
}

function poseArm(arm, goal, pole, s, hand, fold, point) {
  solveArm(arm, goal, pole, s, hand);
  for (let finger = 0; finger < 4; finger++) {
    for (let joint = 0; joint < 3; joint++) {
      const curl = mix(9 + finger, [13, 19, 17, 18][finger] + (joint === 1 ? 4 : 0), fold);
      const pointingCurl = finger === 0 ? [3, 3, 2][joint] : [33, 54, 45][joint];
      B[arm + 3 + finger * 3 + joint].quaternion.copy(R(
        0, s * (joint === 0 ? [0, -1, 0, 0][finger] : 0), -s * mix(curl, pointingCurl, point),
      ));
    }
  }
  B[arm + 15].quaternion.copy(R(s * (10 + 13 * point), -s * 14, -s * (28 + 9 * fold + 8 * point)));
}

function poseSkirt(t, h) {
  const [clothLag] = at(t, [[0,0],[1.04,0],[1.4,-5],[1.86,-3],[2.22,2],[2.48,0],
    [13.47,0],[13.74,7],[14.12,12],[14.38,-3],[14.7,1],[15.03,0]]);
  const cloth = h + .12 * h * (1 - h);
  for (let j = 135; j <= 175; j += 4) {
    const k = Math.floor((j - 135) / 8);
    B[j].quaternion.copy(R(
      (j === 175 ? 125 : [122, 115, 64, 18, -3][k]) * cloth + clothLag * (1 - .16 * k),
      0, j === 175 ? 0 : (j % 8 === 7 ? -1 : 1) * [0, 4, 18, 19, 10][k] * cloth,
    ));
    B[j + 1].quaternion.copy(R((j === 175 ? -16 : [-14, -14, 8, 8, 10][k]) * cloth));
    B[j + 2].quaternion.copy(R((j === 175 ? -19 : [-16, -14, 12, 12, 13][k]) * cloth));
    B[j + 3].quaternion.copy(R((j === 175 ? -55 : [-54, -44, -16, 15, 16][k]) * cloth));
  }
}

function point(a,b,u,radius) {
  return {a,b,u,radius, position:a.clone().lerp(b,u)};
}
function segment(a,b,radius,n) {
  return Array.from({length:n+1},(_,i)=>point(a,b,i/n,radius));
}
function move(p,v) {
  p.a.addScaledVector(v,1-p.u);
  p.b.addScaledVector(v,p.u);
}
function separate(a,b,share) {
  for (const x of a) for (const y of b) {
    const radius=x.radius+y.radius;
    const d=x.position.distanceToSquared(y.position);
    if(d>=radius*radius)continue;
    const correction=x.position.clone().sub(y.position).setLength((radius-Math.sqrt(d))*.14);
    move(x,correction.clone().multiplyScalar(share));
    if(share<1)move(y,correction.multiplyScalar(share-1));
  }
}
function constrain(arm) {
  const {shoulder, elbow, wrist}=arm;
  const delta=wrist.clone().sub(elbow);
  const correction=delta.clone().setLength(.1962).sub(delta);
  wrist.addScaledVector(correction,.7);
  elbow.addScaledVector(correction,-.3);
  elbow.sub(shoulder).setLength(.21217).add(shoulder);
}

function adjustWrist(t, s, wrist, pole) {
  const pulse = (center, width) => Math.exp(-.5*((t-center)/width)**2);
  if (s > 0) {
    wrist.z -= .006*pulse(1.08,.09) + .023*pulse(3.43,.17) + .025*pulse(9.05,.14) + .012*pulse(13.47,.12);
    wrist.x += .016*pulse(4.53,.14) + .003*pulse(7.26,.39);
    pole.x += .011*pulse(4.53,.16);
    pole.z -= .019*pulse(9.05,.13);
    const rest = S((t-1.42)/.55)*S((3.75-t)/.55) + S((t-9.15)/.62)*S((13.75-t)/.45);
    wrist.z -= .006*rest;
    wrist.y -= .006*rest;
    pole.y += .005*rest;
    wrist.x += .005*pulse(4.5,.15);
  } else {
    wrist.z += .015*pulse(3.43,.17);
    wrist.x -= .032*pulse(9.05,.14);
  }
}

// Each variant keeps its own corrected arm paths. The original pose is sampled
// once for collision detection, then again with the smoothed wrists and elbows.
function build(version, basePose = pose) {
  const rework = version === "rework", v5 = version === "v5";
  const paths = [];
  function samples({shoulder,elbow,wrist,edges}) {
    return [...segment(shoulder,elbow,rework ? .048 : .046,5).slice(1),...segment(elbow,wrist,rework ? .053 : .048,6),
      ...edges.flatMap(edge=>segment(wrist,wrist.clone().add(edge),.039,3)).map(p=>({...p,a:wrist,b:wrist}))];
  }
  function collect(t) {
    basePose(t);
    const arms=[59,85].map(i=>({
      shoulder:P(i),elbow:P(i+1),wrist:P(i+2),hand:W(i+2),edges:[P(i+5),P(i+8)].map(v=>v.sub(P(i+2))),
    }));
    const legs=[125,129].flatMap(i=>[
      ...segment(P(i),P(i+1),.076,6),...segment(P(i+1),P(i+2),rework ? .052 : .046,6),
    ]);
    const skirt=[];
    for(let i=135;i<=175;i+=4)skirt.push(...segment(P(i),P(i+3),rework ? .028 : .041,4));
    const obstacles=legs.concat(skirt);
    let low, squat, down, pass, inner;
    if (v5) {
      const face=P(17).add(V(0,.067,-.018).applyQuaternion(W(17)));
      obstacles.push(point(face,face,0,.118));
      low = S((t-3.35)/.8)*S((9.55-t)/.8);
      squat = S((t-1.29)/.58)*S((13.64-t)/.44);
      down = S((t-9.16)/.68)*S((13.62-t)/.37);
      pass = Math.exp(-.5*((t-4.29)/.29)**2)+Math.exp(-.5*((t-8.79)/.27)**2);
      arms[0].wrist.x -= .091*pass;
      arms[0].wrist.y -= .09*low+.053*down;
      arms[0].wrist.z -= .058*low-.039*pass+.04*down;
      arms[0].elbow.z -= .035*low;
      arms[1].wrist.y -= .048*down;
      arms[1].wrist.z -= .033*down+.049*pass;
      inner = arms[0].wrist.clone();
    }
    const pin = rework ? 0 : S((t-4.25)/.53) * S((8.98-t)/.49);
    const ref = pin && arms[1].wrist.clone();
    for(let k=0;k<(v5 ? 64 : 36);k++) {
      const left=samples(arms[0]),right=samples(arms[1]);
      separate(left,right,.43);
      separate(left,obstacles,1);
      separate(right,obstacles,1);
      arms.forEach(constrain);
      if (v5) {
        arms[0].wrist.y -= .27*squat * Math.max(0,arms[0].wrist.y-(.391-.091*low-.056*down));
        arms[1].wrist.y -= .27*squat * Math.max(0,arms[1].wrist.y-(.434-.033*down));
        arms[0].wrist.x += .12*pass*(inner.x-arms[0].wrist.x);
      }
      if (pin) arms[1].wrist.lerp(ref,pin*.38);
    }
    paths.push(arms);
  }
  forEachFrame(frames, collect);

  function smooth(f,get) {
    let total=0;
    const v=V();
    for(let i=-12;i<=12;i++){
      const weight=Math.exp(-.5*(i/(rework ? 5.5 : 4))**2);
      v.addScaledVector(get(paths[Math.max(0,Math.min(frames,f+i))]),weight);
      total+=weight;
    }
    return v.divideScalar(total);
  }
  function correctedPose(t) {
    basePose(t);
    const f=Math.round(t*60);
    for(const [j,i,s] of [[0,59,-1],[1,85,1]]) {
      const wrist=smooth(f,a=>a[j].wrist);
      wrist.lerp(paths[f][j].wrist,1-S(Math.min(t,16.4-t)/.35));
      const pole=smooth(f,a=>a[j].elbow).lerp(paths[f][j].elbow,1-S(Math.min(t,16.4-t)/.35)).sub(P(i));
      if (!rework) adjustWrist(t, s, wrist, pole);
      const hand=Q();
      let sum=0;
      for(let d=-15;d<=15;d++) {
        const weight=Math.exp(-.5*(d/6.5)**2);
        sum+=weight;
        hand.slerp(paths[Math.max(0,Math.min(frames,f+d))][j].hand,weight/sum);
      }
      const ray=wrist.clone().sub(P(i));
      if(ray.length()>.397)wrist.copy(P(i)).add(ray.setLength(.397+.008*Math.tanh((ray.length()-.397)/.008)));
      solveArm(i, wrist, pole, s, hand);
    }
  }

  return { frames, baked: true, pose: correctedPose, hair: [29,30,31,32,34,35,36,38,39,40] };
}

module.exports = { build, at, crouch, head, rightWrist, leftWrist, poseArm, poseSkirt };
