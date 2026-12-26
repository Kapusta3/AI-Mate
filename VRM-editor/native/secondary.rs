use crate::avatar::{Rig, Transform};
use glam::{Mat4, Quat, Vec3};
use serde_json::Value;
use std::collections::HashMap;

#[derive(Clone)]
pub struct Spring {
    skirt: bool,
    hair: bool,
    ear: bool,
    node: usize,
    child: usize,
    stiffness: f32,
    drag: f32,
    gravity: Vec3,
    limit: f32,
    radius: f32,
    colliders: Vec<Collider>,
}
#[derive(Clone, Copy)]
struct Collider {
    node: usize,
    offset: Vec3,
    tail: Vec3,
    radius: f32,
}
fn vec3(v: &Value) -> Vec3 {
    if v.is_object() {
        Vec3::new(number(v, "x", 0.), number(v, "y", 0.), number(v, "z", 0.))
    } else {
        serde_json::from_value(v.clone()).unwrap_or_default()
    }
}
#[derive(Default)]
pub struct SpringState {
    pub(crate) joints: HashMap<usize, (Vec3, Vec3)>,
    ears: EarMotion,
}

impl SpringState {
    pub fn clear(&mut self) {
        self.joints.clear();
        self.ears = EarMotion::default();
    }
}

#[derive(Default)]
struct EarMotion {
    bend: Vec3,
    speed: Vec3,
    tip: Vec3,
}

impl EarMotion {
    fn advance(&mut self, wind: Vec3, dt: f32) {
        if dt > 0.15 {
            *self = Self::default();
            return;
        }
        // A short acceleration flick, sustained lean and underdamped release.
        // Substeps keep the bounce consistent at low overlay frame rates.
        let target = wind.normalize_or_zero() * (wind.length() * 3.6).tanh();
        let steps = (dt * 180.).ceil().max(1.) as usize;
        let h = dt / steps as f32;
        for _ in 0..steps {
            self.speed += ((target - self.bend) * 484. - self.speed * 16.) * h;
            self.bend += self.speed * h;
            self.tip = self.tip.lerp(self.bend, 1. - (-20. * h).exp());
        }
    }
}
fn number(v: &Value, k: &str, f: f32) -> f32 {
    v[k].as_f64().map_or(f, |v| v as f32)
}
fn parse_spring(v: &Value, node: usize, child: usize) -> Spring {
    let dir = &v["gravityDir"];
    let g = if dir.is_object() {
        Vec3::new(
            number(dir, "x", 0.),
            number(dir, "y", -1.),
            number(dir, "z", 0.),
        )
    } else {
        serde_json::from_value(dir.clone()).unwrap_or(Vec3::NEG_Y)
    };
    Spring {
        skirt: false,
        hair: false,
        ear: false,
        node,
        child,
        stiffness: number(v, "stiffness", number(v, "stiffiness", 1.)),
        drag: number(v, "dragForce", 0.4).clamp(0., 1.),
        gravity: g * number(v, "gravityPower", 0.),
        limit: number(
            &v["extensions"]["VRMC_springBone_limit"]["limit"]["cone"],
            "angle",
            std::f32::consts::PI,
        ),
        radius: number(v, "hitRadius", 0.),
        colliders: Vec::new(),
    }
}
pub fn springs(e: &Value, rig: &Rig) -> Vec<Spring> {
    let mut list = vec![];
    let data = &e["VRMC_springBone"];
    let colliders: Vec<Option<Collider>> = data["colliders"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|collider| {
            let shape = collider["shape"]
                .get("sphere")
                .or_else(|| collider["shape"].get("capsule"))?;
            let offset = vec3(&shape["offset"]);
            Some(Collider {
                node: collider["node"].as_u64()? as usize,
                offset,
                tail: if shape["tail"].is_array() {
                    vec3(&shape["tail"])
                } else {
                    offset
                },
                radius: number(shape, "radius", 0.),
            })
        })
        .collect();
    if let Some(chains) = e["VRMC_springBone"]["springs"].as_array() {
        for c in chains {
            let chain_colliders: Vec<_> = c["colliderGroups"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_u64)
                .flat_map(|group| {
                    data["colliderGroups"][group as usize]["colliders"]
                        .as_array()
                        .into_iter()
                        .flatten()
                })
                .filter_map(|index| colliders.get(index.as_u64()? as usize).copied().flatten())
                .filter(|collider| collider.node < rig.base.len())
                .collect();
            if let Some(joints) = c["joints"].as_array() {
                for pair in joints.windows(2) {
                    if let (Some(n), Some(k)) = (pair[0]["node"].as_u64(), pair[1]["node"].as_u64())
                    {
                        let mut spring = parse_spring(&pair[0], n as usize, k as usize);
                        spring.colliders.clone_from(&chain_colliders);
                        list.push(spring);
                    }
                }
            }
        }
    }
    if let Some(groups) = e["VRM"]["secondaryAnimation"]["boneGroups"].as_array() {
        for g in groups {
            let chain_colliders: Vec<_> = g["colliderGroups"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_u64)
                .flat_map(|index| {
                    let group = &e["VRM"]["secondaryAnimation"]["colliderGroups"][index as usize];
                    group["colliders"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(move |collider| {
                            let node = group["node"].as_u64()? as usize;
                            if node >= rig.base.len() {
                                return None;
                            }
                            let mut offset = vec3(&collider["offset"]);
                            offset.z = -offset.z;
                            Some(Collider {
                                node,
                                offset,
                                tail: offset,
                                radius: number(collider, "radius", 0.),
                            })
                        })
                })
                .collect();
            let mut queue: Vec<_> = g["bones"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_u64)
                .map(|i| i as usize)
                .collect();
            while let Some(n) = queue.pop() {
                for (k, parent) in rig.parents.iter().enumerate() {
                    if *parent == Some(n) {
                        let mut spring = parse_spring(g, n, k);
                        spring.colliders.clone_from(&chain_colliders);
                        list.push(spring);
                        queue.push(k);
                    }
                }
            }
        }
    }
    list.retain(|s| s.node < rig.base.len() && s.child < rig.base.len());
    // Identify each ear base and the joint that bends its tip.
    if let Some(&head) = rig.human.get("head") {
        for (name, &node) in &rig.names {
            let name = name.to_ascii_lowercase();
            let Some(side) = name.strip_prefix("ears").or_else(|| name.strip_prefix("ear")) else {
                continue;
            };
            if !matches!(side.trim_start_matches(['_', '.']), "l" | "r" | "l_2" | "r_2")
                || !std::iter::successors(rig.parents[node], |&n| rig.parents[n]).any(|n| n == head)
            {
                continue;
            }
            // Salt has an earring branch. A joint must be integrated once.
            let Some(child) = rig.names.iter().find_map(|(name, &i)| {
                (rig.parents[i] == Some(node) && name.to_ascii_lowercase().starts_with("ear")
                    && !name.to_ascii_lowercase().starts_with("earring")).then_some(i)
            }) else { continue };
            list.retain(|s| s.node != node || s.child == child);
            let s = match list.iter().position(|s| s.node == node) {
                Some(i) => &mut list[i],
                // Alma provides bones without spring metadata.
                None => {
                    list.push(parse_spring(&Value::Null, node, child));
                    list.last_mut().unwrap()
                }
            };
            s.ear = true;
            s.limit = s.limit.min(0.52);
            s.drag = 0.26;
        }
    }
    let skirt = rig.names.get("S_Skirt_Root").copied();
    let hair = rig.names.get("Head (Hair)").copied();
    for s in &mut list {
        let ancestors = std::iter::successors(Some(s.node), |&n| rig.parents[n]);
        s.skirt = ancestors.clone().any(|n| Some(n) == skirt);
        s.hair = ancestors.into_iter().any(|n| Some(n) == hair);
        if s.skirt {
            // Inka's two thigh spheres have a gap between them. Sweep the
            // radius along the thigh so the hem cannot slip through that gap.
            for side in ["leftUpperLeg", "rightUpperLeg"] {
                let Some(&leg) = rig.human.get(side) else { continue };
                let pair: Vec<_> = s.colliders.iter().filter(|c| c.node == leg).copied().collect();
                if let [a,b] = pair.as_slice() {
                    s.colliders.retain(|c| c.node != leg);
                    s.colliders.push(Collider { tail: b.offset, ..*a });
                }
            }
            s.limit = s.limit.min(0.85);
        } else if s.hair {
            s.limit = s.limit.min(0.65);
        }
    }
    list
}
#[derive(Default)]
pub struct ScreenMotion {
    previous: Option<glam::Vec2>,
    speed: Vec3,
    slow: Vec3,
}

impl ScreenMotion {
    pub fn update(&mut self, pos: glam::Vec2, pixels: f32, dt: f32) -> Vec3 {
        let Some(old) = self.previous.replace(pos) else { return Vec3::ZERO };
        let d = (pos - old) / pixels.max(1.);
        if dt <= 0. || dt > 0.15 || d.length() > 0.95 {
            self.speed = Vec3::ZERO;
            self.slow = Vec3::ZERO;
            return Vec3::ZERO;
        }
        let v = (Vec3::new(d.x, -d.y, 0.) / dt).clamp_length_max(5.);
        self.speed = self.speed.lerp(v, 1. - (-32. * dt).exp());
        self.slow = self.slow.lerp(self.speed, 1. - (-7. * dt).exp());
        // Drag persists at constant speed. The transient reverses on braking.
        (self.slow * 0.32 - self.speed * 0.55).clamp_length_max(1.)
    }
}

pub fn simulate(
    rig: &Rig,
    springs: &[Spring],
    clip: Option<&crate::animation::Clip>,
    state: &mut SpringState,
    pose: &mut [Transform],
    dt: f32,
) -> Vec<Mat4> {
    simulate_moving(rig, springs, clip, state, pose, dt, Vec3::ZERO)
}

pub fn simulate_moving(
    rig: &Rig, springs: &[Spring], clip: Option<&crate::animation::Clip>,
    state: &mut SpringState, pose: &mut [Transform], dt: f32, wind: Vec3,
) -> Vec<Mat4> {
    let mut worlds = rig.worlds(pose);
    if dt <= 0. {
        return worlds;
    }
    let skirt_root = rig.names.get("S_Skirt_Root").copied();
    // Rotation of each thigh in pelvis space. The front panels must rise
    // before contact, otherwise a bent knee can trap the cloth underneath.
    let lift = ["leftLowerLeg", "rightLowerLeg"].map(|leg| {
        let Some(&knee) = rig.human.get(leg) else { return 0. };
        let (Some(hip), Some(&pelvis)) = (rig.parents[knee], rig.human.get("hips")) else { return 0. };
        let v = worlds[pelvis].inverse().transform_vector3(
            worlds[knee].w_axis.truncate() - worlds[hip].w_axis.truncate());
        (-v.z).max(0.).atan2(-v.y).min(2.35)
    });
    for s in springs {
        // A keyed joint is driven by the mixer. Discard stale inertia on handoff.
        if clip.is_some_and(|c| c.tracks.iter().any(|(i, _)| *i == s.node))
            && (s.skirt || s.hair || s.ear)
        {
            state.joints.remove(&s.node);
            continue;
        }
        if s.skirt && rig.parents[s.node] == skirt_root {
            let p = rig.base[s.node].p;
            let front = (-p.z / p.length().max(0.001) * 1.4).clamp(0., 1.);
            let left = (0.5 - p.x / 0.08).clamp(0., 1.);
            let pitch = lift[0] * left + lift[1] * (1. - left);
            pose[s.node].q *= Quat::from_rotation_x(front * pitch);
            worlds = rig.worlds(pose);
            continue;
        }
        let origin = worlds[s.node].w_axis.truncate();
        let rest = worlds[s.child].w_axis.truncate();
        let axis = rest - origin;
        let len = axis.length();
        if len < 1e-6 {
            continue;
        }
        // Store velocity per 60 Hz tick. A long idle frame must not launch
        // hair or cloth when the renderer wakes up.
        let (last, velocity) = state.joints.entry(s.node).or_insert((rest, Vec3::ZERO));
        if dt > 0.15 || last.distance(origin) > len * 4. {
            *last = rest;
            *velocity = Vec3::ZERO;
        }
        let ticks = (dt * 60.).clamp(0.01, 3.);
        let drag = (1. - s.drag).powf(ticks);
        let mut projected = *last + *velocity * (drag * ticks)
            + (axis / len * s.stiffness + s.gravity) * (ticks * ticks / 60.);
        if s.hair {
            let flow = Vec3::new(wind.x, wind.y * 0.25, wind.y * 0.6);
            projected += flow * (len.min(0.1) * 0.036 * ticks * ticks);
        }
        projected = origin + (projected - origin).normalize_or_zero() * len;
        for collider in &s.colliders {
            let matrix = worlds[collider.node];
            let p = matrix.transform_point3(collider.offset);
            let segment = matrix.transform_point3(collider.tail) - p;
            let center = p + segment
                * ((projected - p).dot(segment) / segment.length_squared().max(1e-8)).clamp(0., 1.);
            let away = projected - center;
            let radius = (collider.radius + s.radius) * matrix.x_axis.truncate().length();
            if away.length_squared() < radius * radius {
                let edge = center + away.try_normalize().unwrap_or(axis / len) * radius;
                projected = origin + (edge - origin).normalize_or_zero() * len;
            }
        }
        let dir = (projected - origin).normalize_or_zero();
        if dir == Vec3::ZERO {
            continue;
        }
        let mut delta = Quat::from_rotation_arc(axis / len, dir);
        let angle = delta.to_axis_angle().1;
        if angle > s.limit && angle > 0. {
            delta = Quat::IDENTITY.slerp(delta, s.limit / angle);
        }
        let next = origin + delta * axis;
        *velocity = ((next - *last) / ticks).clamp_length_max(len * 0.65);
        *last = next;
        let parent = rig.parents[s.node].map_or(Quat::IDENTITY, |p| {
            worlds[p].to_scale_rotation_translation().1
        });
        pose[s.node].q = parent.inverse() * delta * parent * pose[s.node].q;
        worlds = rig.worlds(pose);
    }
    // Apply drag after VRM physics so it cannot fight the tip springs. Rotate
    // in head space: a sideways pull moves both ears together, lifting the
    // character folds them outwards, and the tips trail behind the bases.
    if let Some(&head) = rig.human.get("head") && springs.iter().any(|s| s.ear) {
        let rotation = worlds[head].to_scale_rotation_translation().1;
        state.ears.advance(rotation.inverse() * wind, dt);
        let motion = &state.ears;
        if motion.bend.length_squared() + motion.tip.length_squared() > 1e-7 {
            for s in springs.iter().filter(|s| s.ear) {
                let side = (rig.rest[s.node].w_axis.x - rig.rest[head].w_axis.x).signum();
                for (i, flow, amount) in [(s.node, motion.bend, 0.73), (s.child, motion.tip, 0.28)] {
                    if clip.is_some_and(|c| c.tracks.iter().any(|(n, _)| *n == i)) {
                        continue;
                    }
                    let roll = (-flow.x + side * flow.y).clamp(-1.1, 1.1);
                    let turn = Quat::from_rotation_z(amount * roll)
                        * Quat::from_rotation_x(amount * (flow.z + 0.3 * flow.y));
                    let parent = worlds[rig.parents[i].unwrap()].to_scale_rotation_translation().1;
                    let basis = parent.inverse() * rotation;
                    pose[i].q = basis * turn * basis.inverse() * pose[i].q;
                }
            }
            worlds = rig.worlds(pose);
        }
    }
    worlds
}
pub type Expressions = HashMap<String, Vec<(usize, usize, f32)>>;
pub fn expressions(e: &Value, nodes: &[Value]) -> Expressions {
    let mut result = Expressions::new();
    for group in ["preset", "custom"] {
        if let Some(map) = e["VRMC_vrm"]["expressions"][group].as_object() {
            for (name, v) in map {
                for b in v["morphTargetBinds"].as_array().into_iter().flatten() {
                    if let (Some(n), Some(i)) = (b["node"].as_u64(), b["index"].as_u64()) {
                        result.entry(name.clone()).or_default().push((
                            n as usize,
                            i as usize,
                            number(b, "weight", 1.),
                        ));
                    }
                }
            }
        }
    }
    for v in e["VRM"]["blendShapeMaster"]["blendShapeGroups"]
        .as_array()
        .into_iter()
        .flatten()
    {
        let name = v["presetName"]
            .as_str()
            .filter(|s| *s != "unknown")
            .or(v["name"].as_str())
            .unwrap_or("");
        for b in v["binds"].as_array().into_iter().flatten() {
            if let (Some(mesh), Some(i)) = (b["mesh"].as_u64(), b["index"].as_u64()) {
                for (n, node) in nodes
                    .iter()
                    .enumerate()
                    .filter(|(_, n)| n["mesh"].as_u64() == Some(mesh))
                {
                    let _ = node;
                    result.entry(name.into()).or_default().push((
                        n,
                        i as usize,
                        number(b, "weight", 100.) * 0.01,
                    ));
                }
            }
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn eku_visible_ear_drag() -> anyhow::Result<()> {
        let project = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let a = crate::avatar::load(&project.join("assets/models/eku.vrm"))?;
        let rig = &a.rig;
        let clip = crate::animation::load(&project.join("mods/drag-animation/assets/floating.fbx"), rig, &Value::Null)?;
        let mut base = rig.base.clone();
        clip.sample(0.25, &mut base);
        let part = a.parts.iter().find(|p| p.node == rig.names["Eku_Ear"]).unwrap();
        let skin = &a.skins[part.skin.unwrap()];
        // Approximate pixels per metre at 698 px height and 3 m camera distance.
        let pixels = 236.;
        let project_tip = |world: &[Mat4], side: f32| {
            let v = part.vertices.iter().filter(|v| v.pos[0] * side > 0.)
                .max_by(|a,b| a.pos[1].total_cmp(&b.pos[1])).unwrap();
            let mut point = Vec3::ZERO;
            for (&joint, weight) in v.joints.iter().zip(v.weights) {
                let (node, bind) = skin[joint as usize];
                point += (world[node] * bind).transform_point3(v.pos.into()) * weight;
            }
            point.truncate() * pixels
        };
        let rest = rig.worlds(&base);
        for dir in [glam::Vec2::X, glam::Vec2::Y] {
            let mut motion = ScreenMotion::default();
            let mut state = SpringState::default();
            for i in 0..=60 {
                let wind = motion.update(dir * (i.min(24) as f32 * 5.), pixels, 1./60.);
                let w = simulate_moving(rig, &a.springs, Some(&clip), &mut state, &mut base.clone(), 1./60., wind);
                if [12, 24, 36, 60].contains(&i) {
                    let shifts = [-1.,1.].map(|s| project_tip(&w,s).distance(project_tip(&rest,s)));
                    for shift in shifts {
                        if i == 60 {
                            assert!(shift < 0.5, "ear did not settle: {shift}px");
                        } else {
                            assert!(shift > 3., "weak drag or rebound at frame {i}: {shift}px");
                        }
                    }
                }
            }
        }
        Ok(())
    }

    #[test]
    fn drag_ears() -> anyhow::Result<()> {
        let project = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        for model in ["eku", "inka", "Rusk", "salt", "alma"] {
            let a = crate::avatar::load(&project.join(format!("assets/models/{model}.vrm")))?;
            let rig = &a.rig;
            let ears: Vec<_> = a.springs.iter().filter(|s| s.ear).cloned().collect();
            assert_eq!(ears.len(), 2, "{model}");
            let clip = crate::animation::load(&project.join("mods/drag-animation/assets/floating.fbx"), rig, &Value::Null)?;
            let mut base = rig.base.clone();
            clip.sample(0., &mut base);
            let rest = rig.worlds(&base);
            for fps in [30, 60, 120] {
                let dt = 1. / fps as f32;
                let mut motion = ScreenMotion::default();
                let mut state = SpringState::default();
                let mut rebound = [0_f32; 2];
                for i in 0..=fps * 2 {
                    let pos = glam::Vec2::X * (i as f32 * dt).min(0.5) * 480.;
                    let wind = motion.update(pos, 240., dt);
                    let mut pose = base.clone();
                    let w = simulate_moving(rig, &ears, Some(&clip), &mut state, &mut pose, dt, wind);
                    for (j, s) in ears.iter().enumerate() {
                        let axis = |m: &[Mat4]| (m[s.child].w_axis - m[s.node].w_axis).truncate().normalize();
                        let dx = axis(&w).x - axis(&rest).x;
                        if i == fps / 2 {
                            println!("{model} {fps} {j} dx {dx}");
                            assert!(dx < -0.035);
                        } else if i > fps / 2 {
                            rebound[j] = rebound[j].max(dx);
                        }
                        if i == fps * 2 {
                            assert!(dx.abs() < 0.005);
                        }
                    }
                }
                assert!(rebound.iter().all(|&x| x > 0.005), "{model} {fps} {rebound:?}");
            }
        }
        Ok(())
    }

    #[test]
    fn drag_hair() -> anyhow::Result<()> {
        let project = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let a = crate::avatar::load(&project.join("assets/models/inka.vrm"))?;
        let rig = &a.rig;
        let clip = crate::animation::load(&project.join("mods/drag-animation/assets/floating.fbx"), rig, &Value::Null)?;
        let tip = rig.names["Back.004"];
        for fps in [30, 60, 120] {
            let mut motion = ScreenMotion::default();
            let mut state = SpringState::default();
            let mut base = rig.base.clone();
            clip.sample(0., &mut base);
            let x = rig.worlds(&base)[tip].w_axis.x;
            let mut delta = 0.;
            for i in 0..=fps*3 {
                let t = i as f32 / fps as f32;
                let pos = glam::Vec2::X * (t - 0.1).clamp(0., 0.5) * 480.;
                let dt = 1. / fps as f32;
                let wind = motion.update(pos, 240., dt);
                let mut pose = base.clone();
                let w = simulate_moving(rig, &a.springs, Some(&clip), &mut state, &mut pose, dt, wind);
                delta = w[tip].w_axis.x - x;
                if i == fps/2 {
                    println!("{fps} fps: {delta} m");
                    assert!((-0.2..-0.035).contains(&delta));
                }
            }
            assert!(delta.abs() < 0.005);
        }
        Ok(())
    }

    #[test]
    fn inka_seated_and_hair() -> anyhow::Result<()> {
        let project = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let avatar = crate::avatar::load(&project.join("assets/models/inka.vrm"))?;
        let rig = &avatar.rig;
        let front = rig.names["S_Skirt.001_Const_L"];
        let hair = rig.names["Back 1"];
        let mut state = SpringState::default();
        for fps in [30., 60., 120.] {
            state.clear();
            for frame in 0..24 {
                let mut pose = rig.base.clone();
                pose[rig.human["head"]].q *= Quat::from_rotation_x(if frame < 5 {0.} else {0.25});
                pose[rig.human["leftUpperLeg"]].q *= Quat::from_rotation_x(1.5);
                let world = simulate(rig, &avatar.springs, None, &mut state, &mut pose, 1./fps);
                assert!(world.iter().all(|w| w.is_finite()));
                assert!(pose[front].q.angle_between(rig.base[front].q) > 1.1);
                let tilt = pose[hair].q.angle_between(rig.base[hair].q);
                if frame == 5 { assert!(tilt > 0.001); }
                assert!(tilt < 0.651);
            }
        }
        Ok(())
    }
}
