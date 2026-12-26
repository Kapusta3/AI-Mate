use crate::{
    animation::Clip,
    avatar::{Rig, Transform},
};
use glam::{Mat4, Quat, Vec3};
use std::{collections::BTreeMap, path::Path};
use anyhow::{Context, Result};
use serde_json::{Value, json};

#[derive(Clone, Copy, Default, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Auto,
    Plant,
    Step,
    Off,
}

fn settings(path: &Path) -> Result<Value> {
    let file = path.with_file_name("ground.json");
    if !file.try_exists()? {
        return Ok(json!({}));
    }
    let data = crate::project::read(&file)?;
    anyhow::ensure!(data.is_object(), "Ожидается объект JSON");
    Ok(data)
}

impl Mode {
    pub fn load(path: &Path) -> Result<Self> {
        let data = settings(path)?;
        let name = path.file_name().and_then(|s| s.to_str()).context("Некорректное имя файла")?;
        Ok(match data.get(name) {
            Some(value) => serde_json::from_value(value.clone())?,
            None => Self::Auto,
        })
    }

    pub fn save(self, path: &Path) -> Result<()> {
        // Read again at commit time to preserve edits to other clips.
        let mut data = settings(path)?;
        let name = path.file_name().and_then(|s| s.to_str()).context("Некорректное имя файла")?;
        if self == Self::Auto {
            if data.as_object_mut().unwrap().remove(name).is_none() {
                return Ok(());
            }
        } else {
            data[name] = json!(self);
        }
        crate::project::save(&path.with_file_name("ground.json"), &data)
    }
}

fn position(w: &[Mat4], i: usize) -> Vec3 {
    w[i].w_axis.truncate()
}
fn world_rotation(w: &[Mat4], i: usize) -> Quat {
    w[i].to_scale_rotation_translation().1
}
fn local(rig: &Rig, w: &[Mat4], i: usize, world: Quat) -> Quat {
    rig.parents[i].map_or(Quat::IDENTITY, |p| world_rotation(w, p).inverse()) * world
}
fn aim(rig: &Rig, p: &mut [Transform], i: usize, end: usize, target: Vec3) {
    let w = rig.worlds(p);
    let a = position(&w, i);
    let from = (position(&w, end) - a).normalize_or_zero();
    let to = (target - a).normalize_or_zero();
    if from.length_squared() > 0.9 && to.length_squared() > 0.9 {
        p[i].q = local(
            rig,
            &w,
            i,
            Quat::from_rotation_arc(from, to) * world_rotation(&w, i),
        );
    }
}
struct Leg {
    upper: usize,
    knee: usize,
    foot: usize,
    toes: Option<usize>,
    thigh: f32,
    shin: f32,
    target: Vec3,
    forward: Vec3,
    sole: Quat,
}
/// Hold the supporting foot in the clip's initial coordinate system.
/// Release the anchor during a step and limit the correction for sliding clips.
#[derive(Default)]
struct Support {
    anchor: Option<(usize, Vec3)>,
    correction: Vec3,
}

impl Support {
    fn update(&mut self, feet: [Vec3; 2], height: f32, rate: f32) -> Vec3 {
        let tolerance = 0.025 * height;
        let lowest = usize::from(feet[1].y < feet[0].y);
        let mut target = Vec3::ZERO;
        if feet[lowest].y <= tolerance {
            let (side, anchor) = self.anchor
                .filter(|(i, _)| feet[*i].y <= tolerance * 1.5)
                .unwrap_or((lowest, feet[lowest] + self.correction));
            let drift = (anchor - feet[side]).with_y(0.);
            target = drift.clamp_length_max(0.06 * height);
            self.anchor = Some((side, feet[side] + target));
        } else {
            self.anchor = None;
        }
        let limit = 0.65 * height / rate;
        self.correction += (target - self.correction).clamp_length_max(limit);
        self.correction
    }
}

pub fn align(mode: Mode, c: &mut Clip, rig: &Rig, offset: f32) {
    if mode == Mode::Off {
        return;
    }
    let idx = |k: &str| rig.human.get(k).copied();
    let (Some(hips), Some(head)) = (idx("hips"), idx("head")) else {
        return;
    };
    let mut initial = rig.base.clone();
    c.sample(0., &mut initial);
    let w = rig.worlds(&initial);
    let mut legs = vec![];
    for side in ["left", "right"] {
        let k = |s: &str| idx(&format!("{side}{s}"));
        let (Some(up), Some(knee), Some(foot)) = (k("UpperLeg"), k("LowerLeg"), k("Foot")) else {
            return;
        };
        let toes = k("Toes");
        let p = position(&rig.rest, foot);
        let mut target = position(&w, foot);
        target.y = p.y + offset;
        let forward =
            toes.map_or(Vec3::Z, |i| position(&w, i) - position(&w, foot)) * Vec3::new(1., 0., 1.);
        let f = forward.try_normalize().unwrap_or(Vec3::Z);
        let rest_dir = toes
            .and_then(|i| ((position(&rig.rest, i) - p) * Vec3::new(1., 0., 1.)).try_normalize())
            .unwrap_or(Vec3::Z);
        legs.push(Leg {
            upper: up,
            knee,
            foot,
            toes,
            thigh: position(&rig.rest, up).distance(position(&rig.rest, knee)),
            shin: position(&rig.rest, knee).distance(p),
            target,
            forward: f,
            sole: Quat::from_rotation_y(rest_dir.cross(f).y.atan2(rest_dir.dot(f)))
                * world_rotation(&rig.rest, foot),
        });
    }
    let feet = |world: &[Mat4]| {
        legs.iter()
            .flat_map(|l| [Some(l.foot), l.toes])
            .flatten()
            .map(|i| position(world, i).y)
            .fold(f32::INFINITY, f32::min)
    };
    let floor = feet(&rig.rest) + offset;
    let plant = mode == Mode::Plant;
    let stepping = mode == Mode::Step;
    let len = c.tracks.first().map_or(0, |(_, keys)| keys.len());
    let mut tracks = BTreeMap::<usize, Vec<Transform>>::new();
    let mut lowest = f32::INFINITY;
    let mut contacts = Vec::with_capacity(len);
    let mut support = Support::default();
    let height = position(&rig.rest, hips).y.abs().max(0.01);
    let mut pose = rig.base.clone();
    let hip_drop = legs
        .iter()
        .map(|l| position(&w, l.foot).y - l.target.y)
        .fold(0., f32::max);
    for k in 0..len {
        pose.clone_from_slice(&rig.base);
        c.sample(k as f32 / c.rate, &mut pose);
        let w = rig.worlds(&pose);
        // Targets are fixed in the space of the first frame. Undo this frame's
        // root transform before solving in the model's bone coordinates.
        let mut root = c.motion(0., k as f32 / c.rate, true);
        if rig.vrm0 {
            root.p *= Vec3::new(-1., 1., -1.);
        }
        let inverse_turn = root.q.inverse();
        let target = |leg: &Leg| inverse_turn * (leg.target - root.p);
        let mut correction = 0.;
        if plant {
            let mut drop = hip_drop;
            for l in &legs {
                let d = position(&w, l.upper) - target(l);
                let reach = (l.thigh + l.shin) * 0.999;
                drop = drop.max(d.y - (reach * reach - d.x * d.x - d.z * d.z).max(0.).sqrt());
            }
            correction = -drop;
        } else if stepping {
            correction = floor - feet(&w) - root.p.y;
        } else {
            let leg = |m: &[Mat4]| {
                position(m, hips).y
                    - legs
                        .iter()
                        .map(|l| position(m, l.foot).y)
                        .fold(f32::INFINITY, f32::min)
            };
            let torso = |m: &[Mat4]| position(m, head).y - position(m, hips).y;
            if torso(&w) >= torso(&rig.rest) * 0.8 && leg(&w) >= leg(&rig.rest) * 0.75 {
                let contact = feet(&w) + root.p.y;
                lowest = lowest.min(contact);
                contacts.push(Some(contact));
            } else {
                contacts.push(None);
            }
        }
        let inverse = rig.parents[hips].map_or(Mat4::IDENTITY, |i| w[i].inverse());
        pose[hips].p += inverse.transform_vector3(Vec3::Y * correction);
        if !plant && !c.root.is_empty() {
            let gap = |l: &Leg| {
                let foot = position(&w, l.foot);
                let mut y = foot.y - position(&rig.rest, l.foot).y;
                if let Some(i) = l.toes {
                    y = y.min(position(&w, i).y - position(&rig.rest, i).y);
                }
                (root.p + root.q * foot).with_y(y + root.p.y + correction - offset)
            };
            let shift = support.update([gap(&legs[0]), gap(&legs[1])], height, c.rate);
            pose[hips].p += inverse.transform_vector3(inverse_turn * shift);
        }
        if plant {
            for l in &legs {
                if l.thigh < 1e-5 || l.shin < 1e-5 {
                    continue;
                }
                let w = rig.worlds(&pose);
                let origin = position(&w, l.upper);
                let offset = target(l) - origin;
                let d = offset
                    .length()
                    .clamp((l.thigh - l.shin).abs() + 1e-5, l.thigh + l.shin);
                let line = offset.normalize_or_zero();
                let forward = inverse_turn * l.forward;
                let bend = (forward - line * forward.dot(line)).normalize_or_zero();
                let along = (l.thigh * l.thigh - l.shin * l.shin + d * d) / (2. * d);
                let away = (l.thigh * l.thigh - along * along).max(0.).sqrt();
                aim(
                    rig,
                    &mut pose,
                    l.upper,
                    l.knee,
                    origin + line * along + bend * away,
                );
                aim(rig, &mut pose, l.knee, l.foot, origin + line * d);
                pose[l.foot].q = local(rig, &rig.worlds(&pose), l.foot, inverse_turn * l.sole);
                if let Some(i) = l.toes {
                    pose[i].q = rig.base[i].q;
                }
                for i in [Some(l.upper), Some(l.knee), Some(l.foot), l.toes]
                    .into_iter()
                    .flatten()
                {
                    tracks.entry(i).or_default().push(pose[i]);
                }
            }
        }
        tracks.entry(hips).or_default().push(pose[hips]);
    }
    if !plant && !stepping {
        if !lowest.is_finite() {
            return;
        }
        let inverse = rig.parents[hips].map_or(Mat4::IDENTITY, |i| rig.rest[i].inverse());
        let tolerance = height * 0.045;
        for (p, contact) in tracks.get_mut(&hips).unwrap().iter_mut().zip(contacts) {
            // Remove small support-foot height errors, fading out on takeoff.
            let gap = contact.map_or(0., |height| height - lowest);
            let weight = if c.root.is_empty() { 0. } else {
                (2. - gap / tolerance.max(1e-5)).clamp(0., 1.)
            };
            p.p += inverse.transform_vector3(Vec3::Y * (floor - lowest - weight * gap));
        }
    }
    c.tracks.retain(|(node, _)| !tracks.contains_key(node));
    c.tracks.extend(tracks);
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clip_settings_preserve_neighbors_and_invalid_files() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let clip = dir.path().join("Шаг.fbx");
        let other = dir.path().join("Idle.anim");
        let file = dir.path().join("ground.json");
        assert_eq!(Mode::load(&clip)?, Mode::Auto);
        Mode::Plant.save(&other)?;
        for mode in [Mode::Step, Mode::Off, Mode::Plant, Mode::Auto] {
            mode.save(&clip)?;
            assert_eq!(Mode::load(&clip)?, mode);
            assert_eq!(Mode::load(&other)?, Mode::Plant);
        }
        assert_eq!(crate::project::read(&file)?, json!({"Idle.anim":"plant"}));
        for broken in ["{", "[]"] {
            std::fs::write(&file, broken)?;
            assert!(Mode::Step.save(&clip).is_err());
            assert_eq!(std::fs::read_to_string(&file)?, broken);
        }
        Ok(())
    }

    #[test]
    fn stance_locks_until_the_foot_lifts() {
        let mut support = Support::default();
        for i in 0..10 {
            let foot = Vec3::X * (i as f32 * 0.004);
            let shift = support.update([foot, Vec3::Y * 0.1], 1., 60.);
            assert!((foot + shift).length() < 1e-5);
        }
        for _ in 0..5 {
            support.update([Vec3::Y; 2], 1., 60.);
        }
        assert_eq!(support.correction, Vec3::ZERO);
        assert!(support.anchor.is_none());
    }
}
