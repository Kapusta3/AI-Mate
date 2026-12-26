import fs from 'node:fs';
import path from 'node:path';
import * as T from 'three';
import {FBXLoader} from 'three/examples/jsm/loaders/FBXLoader.js';
import base from './base.cjs';
import encode from './encode.cjs';

const dir = process.argv[2];
const bones = base.g.extensions.VRM.humanoid.humanBones;
const zUp = new T.Quaternion(0, Math.SQRT1_2, Math.SQRT1_2, 0);
const Q = () => new T.Quaternion();
function sourceName(bone) {
  if (bone === 'chest') return 'Upper_Chest';
  const [, side, part] = bone.match(/^(left|right)?(.+)$/);
  return part[0].toUpperCase()+part.slice(1).replace(/[A-Z]/g, '_$&')+
    (side ? '_'+side[0].toUpperCase() : '');
}
const parse = bytes => new FBXLoader().parse(Uint8Array.from(bytes).buffer, '');
function mixamoName(bone) {
  const [, side, part] = bone.match(/^(left|right)?(.+)$/);
  const finger = part.match(/^(Thumb|Index|Middle|Ring|Little)(Proximal|Intermediate|Distal)$/);
  const limb = finger ? 'Hand'+(finger[1]==='Little'?'Pinky':finger[1])+
    ({Proximal:1,Intermediate:2,Distal:3}[finger[2]]) :
    ({chest:'Spine2',UpperArm:'Arm',LowerArm:'ForeArm',UpperLeg:'UpLeg',LowerLeg:'Leg',Toes:'ToeBase'}[part]
      || part[0].toUpperCase()+part.slice(1));
  return 'mixamorig'+(side ? side==='left'?'Left':'Right' : '')+limb;
}
const interactions = ['floating.fbx','portal_disappear.fbx','portal_appear.fbx','sit_down.fbx'];
for (const file of process.argv.includes('--greet') ? ['greet.fbx'] : process.argv.includes('--interactions') ? interactions :
    fs.readdirSync(dir).filter(n=>/^(idle_|sit_(?!dance|down)).*\.fbx$/.test(n))) {
  const seated = file.startsWith('sit_');
  const portal = file.startsWith('portal_'), drag = file==='floating.fbx';
  const axes = portal || drag ? new T.Quaternion(0,1,0,0) : zUp;
  const scene = parse(fs.readFileSync(path.join(dir,file)));
  const clip = scene.animations[0];
  if (portal) {
    // Both FBX parents are named Armature. Only the inner one carries the jump.
    scene.getObjectByName('Hips').parent.name = 'PortalRoot';
    for (const track of clip.tracks.slice(3,6))
      track.name = track.name.replace('Armature.', 'PortalRoot.');
  }
  const frames = Math.round(60*(portal ? 2 : drag ? clip.duration/0.75 : clip.duration));
  const tracks = {pos:[]}, byNode = new Map();
  for (const {bone,node} of bones) {
    let name = drag ? mixamoName(bone) : sourceName(bone);
    if (portal) name = name.replace('Upper_Chest','Chest').replace(/_([LR])$/, '$1')
      .replace(/^Foot([LR])$/, 'Foot$1001').replace(/^Toes([LR])$/, 'Foot$1002');
    const src = scene.getObjectByName(name);
    if (!src) throw Error(name);
    const parent = base.g.nodes.findIndex(n=>n.children?.includes(node));
    // World-space bind deltas fold both source chest joints into Inka's chest.
    byNode.set(node,{src,parent,bind:src.getWorldQuaternion(Q()).invert(),delta:Q()});
    tracks[node]=[];
  }
  const hips = byNode.get(1).src, origin = hips.getWorldPosition(new T.Vector3());
  const rest = base.g.nodes[1].translation, scale = rest[1]/(portal || drag ? origin.y : origin.z);
  const mixer = new T.AnimationMixer(scene);
  const action = mixer.clipAction(clip).setLoop(T.LoopOnce,1);
  action.clampWhenFinished=true;
  action.play();
  for (let k=0;k<=frames;k++) {
    mixer.setTime(k*clip.duration/frames);
    scene.updateMatrixWorld(true);
    for(const {src,bind,delta} of byNode.values())
      delta.setFromRotationMatrix(src.matrixWorld).normalize().multiply(bind)
        .premultiply(axes).multiply(axes.clone().invert());
    for (const [node,{parent,delta}] of byNode) {
      const q = byNode.has(parent) ? byNode.get(parent).delta.clone().invert().multiply(delta) : delta;
      tracks[node].push(...q.normalize().toArray());
    }
    const p = hips.getWorldPosition(new T.Vector3()).sub(origin).applyQuaternion(axes).multiplyScalar(scale);
    // Keep the seat anchored instead of moving the whole actor behind the edge.
    if (seated) p.z = 0;
    if (drag) p.y -= 0.25;
    tracks.pos.push(...p.add(new T.Vector3(...rest)).toArray());
  }
  const bytes = encode({tracks,T,g:structuredClone(base.g),bones,frames,baked:false});
  const out = parse(bytes).animations[0];
  if (!out.validate() || Math.abs(out.duration-frames/60)>0.01 || out.tracks.length<40)
    throw Error(file+' invalid export');
  const folder = file==='greet.fbx' ? 'double-click-reaction' : drag ? 'drag-animation' : seated || portal ? 'sit-on-edge' : 'idle-variations';
  const dest = '../../mods/'+folder+'/assets/'+(file==='sit_down.fbx'?'perch_down.fbx':file);
  fs.writeFileSync(dest,bytes);
  if (interactions.includes(file))
    fs.copyFileSync('../../mods/sit-on-edge/assets/sit_crosslegs.fbx.root.json',dest+'.root.json');
  console.log(file,frames,out.tracks.length);
}
