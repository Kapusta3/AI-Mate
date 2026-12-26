use crate::{animation::Clip, avatar::Rig};
use glam::{Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    sync::atomic::AtomicUsize,
};

pub static REVISION: AtomicUsize = AtomicUsize::new(0);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Delta {
    pub p: Vec3,
    pub q: Quat,
}
impl Delta {
    pub fn face_seated(&mut self, target: Quat, dt: f32) {
        let weight = 1. - (-14. * dt.clamp(0., 0.1)).exp();
        self.q = self.q.slerp(target, weight).normalize();
    }

    pub fn restore_heading(&mut self, dt: f32) {
        let angle = self.q.angle_between(Quat::IDENTITY);
        let step = std::f32::consts::TAU * dt.clamp(0., 0.1);
        self.q = if angle <= step {
            Quat::IDENTITY
        } else {
            self.q.slerp(Quat::IDENTITY, step / angle).normalize()
        };
    }

    pub fn then(self, next: Self) -> Self {
        Self {
            p: self.p + self.q * next.p,
            q: (self.q * next.q).normalize(),
        }
    }
    fn to(self, end: Self) -> Self {
        let inverse = self.q.inverse();
        Self {
            p: inverse * (end.p - self.p),
            q: (inverse * end.q).normalize(),
        }
    }
    pub fn blend(self, b: Self, t: f32) -> Self {
        Self {
            p: self.p.lerp(b.p, t),
            q: self.q.slerp(b.q, t),
        }
    }
}
impl Clip {
    fn at(&self, time: f32) -> Delta {
        let last = self.root.len() - 1;
        if time >= self.duration {
            return self.root[last];
        }
        let frame = time * self.rate;
        let i = (frame as usize).min(last);
        self.root[i].blend(self.root[(i + 1).min(last)], frame.fract())
    }
    pub fn motion(&self, start: f32, dt: f32, once: bool) -> Delta {
        if self.root.len() < 2 || dt <= 0. || (once && start >= self.duration) {
            return Delta::default();
        }
        let mut end = start + dt;
        let mut delta = self.at(start).to(self.at(end));
        if !once && end > self.duration {
            end -= self.duration;
            while end > 0. {
                delta = delta.then(self.root[0].to(self.at(end)));
                end -= self.duration;
            }
        }
        delta
    }
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum Height {
    Original,
    Center,
    Feet,
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct Options {
    pub bake_rotation: bool,
    pub original_rotation: bool,
    pub angle: f32,
    pub bake_y: bool,
    pub height: Height,
    pub offset: f32,
    pub bake_xz: bool,
    pub original_xz: bool,
    pub loop_pose: bool,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            bake_rotation: true,
            original_rotation: true,
            angle: 0.,
            bake_y: true,
            height: Height::Feet,
            offset: 0.,
            bake_xz: false,
            original_xz: false,
            loop_pose: false,
        }
    }
}
pub fn file(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".root.json");
    name.into()
}

fn yaw(q: Quat) -> f32 {
    let v = q * Vec3::Z;
    v.x.atan2(v.z)
}

pub fn process(c: &mut Clip, rig: &Rig, opt: Options) {
    let Some(&hip) = rig.human.get("hips") else {
        return;
    };
    let n = c.tracks[0].1.len();
    let mut pose = rig.base.clone();
    let rest = rig.rest[hip].w_axis.truncate();
    let mut output = Vec::with_capacity(n);
    let mut initial = None;
    let bones = [
        ("hips", 16.),
        ("spine", 20.),
        ("chest", 14.),
        ("head", 8.),
        ("leftUpperLeg", 10.),
        ("rightUpperLeg", 10.),
        ("leftLowerLeg", 5.),
        ("rightLowerLeg", 5.),
        ("leftFoot", 1.5),
        ("rightFoot", 1.5),
        ("leftUpperArm", 3.),
        ("rightUpperArm", 3.),
        ("leftLowerArm", 1.5),
        ("rightLowerArm", 1.5),
    ];
    let weights: Vec<_> = bones
        .iter()
        .filter_map(|(name, m)| rig.human.get(*name).map(|&i| (i, *m)))
        .collect();
    let mass: f32 = weights.iter().map(|(_, m)| m).sum();
    let feet: Vec<_> = ["leftFoot", "rightFoot", "leftToes", "rightToes"]
        .iter()
        .filter_map(|name| rig.human.get(*name).copied())
        .collect();
    let upper = rig
        .human
        .get("chest")
        .or_else(|| rig.human.get("spine"))
        .copied()
        .unwrap_or(hip);
    for k in 0..n {
        for (i, keys) in &c.tracks {
            pose[*i] = keys[k];
        }
        let mut w = rig.worlds(&pose);
        let (body_position, body_rotation) = c.body.get(k).copied().unwrap_or_default();
        let parent = rig.parents[hip].map_or(Mat4::IDENTITY, |i| w[i]);
        let pq = parent.to_scale_rotation_translation().1;
        // RootQ describes the whole body. Counter the spine's contribution so
        // its rotation is not counted twice when the hips drive the skeleton.
        if let Some(target) = body_rotation {
            let relative = |i: usize| {
                w[i].to_scale_rotation_translation().1
                    * rig.rest[i].to_scale_rotation_translation().1.inverse()
            };
            let actual = relative(hip).slerp(relative(upper), 0.5);
            pose[hip].q = (pq.inverse() * target * actual.inverse() * pq * pose[hip].q).normalize();
            w = rig.worlds(&pose);
        }
        let measured = weights.iter().fold(Vec3::ZERO, |a, &(i, m)| {
            a + (w[i].w_axis - rig.rest[i].w_axis).truncate() * m
        }) / mass;
        // The entire humanoid descends from the pelvis, so a single translation
        // places its mass center on RootT without changing any joint angles.
        let shift = body_position.map_or(Vec3::ZERO, |p| p - measured);
        let point = |i: usize| w[i].w_axis.truncate();
        let delta = |i: usize| point(i) + shift - rig.rest[i].w_axis.truncate();
        let center = body_position.unwrap_or(measured);
        let rotation = |i: usize| {
            w[i].to_scale_rotation_translation().1
                * rig.rest[i].to_scale_rotation_translation().1.inverse()
        };
        let heading = if opt.original_rotation {
            yaw(rotation(hip))
        } else {
            yaw(body_rotation.unwrap_or_else(|| rotation(hip).slerp(rotation(upper), 0.5)))
        };
        let mut origin = if opt.original_xz { delta(hip) } else { center };
        origin.y = match opt.height {
            Height::Original => delta(hip).y,
            Height::Center => center.y,
            Height::Feet => feet
                .iter()
                .map(|&i| delta(i).y)
                .reduce(f32::min)
                .unwrap_or(center.y),
        };
        let (first, angle) = *initial.get_or_insert((origin, heading));
        if opt.bake_xz {
            let anchor = if opt.original_xz { Vec3::ZERO } else { first };
            origin.x = anchor.x;
            origin.z = anchor.z;
        }
        if opt.bake_y {
            origin.y = if opt.height == Height::Original {
                0.
            } else {
                first.y
            };
        }
        let turn = if opt.bake_rotation {
            if opt.original_rotation { 0. } else { angle }
        } else {
            heading
        };
        let correction = Quat::from_rotation_y(-turn - opt.angle.to_radians());
        let mut p = origin;
        if rig.vrm0 {
            p.x = -p.x;
            p.z = -p.z;
        }
        c.root.push(Delta {
            p,
            q: correction.inverse(),
        });
        let mut h = pose[hip];
        h.p = parent
            .inverse()
            .transform_point3(rest + correction * (delta(hip) - origin) + Vec3::Y * opt.offset);
        h.q = (pq.inverse() * correction * pq * h.q).normalize();
        output.push(h);
    }
    c.tracks.retain(|(i, _)| *i != hip);
    c.tracks.push((hip, output));
    c.body.clear();
    if opt.loop_pose && n > 1 {
        for (_, keys) in &mut c.tracks {
            let a = keys[0];
            let b = keys[n - 1];
            for (k, key) in keys.iter_mut().enumerate() {
                let t = k as f32 / (n - 1) as f32;
                key.p += (a.p - b.p) * t;
                key.q = (Quat::IDENTITY.slerp(a.q * b.q.inverse(), t) * key.q).normalize();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::avatar::Transform;
    fn setup() -> (Rig, Clip) {
        let t = |p| Transform {
            p,
            q: Quat::IDENTITY,
            s: Vec3::ONE,
        };
        let base = vec![t(Vec3::Y), t(-Vec3::Y), t(-Vec3::Y)];
        let mut rig = Rig {
            base: base.clone(),
            parents: vec![None, Some(0), Some(0)],
            order: vec![0, 1, 2],
            names: Default::default(),
            human: [
                ("hips".into(), 0),
                ("leftFoot".into(), 1),
                ("rightFoot".into(), 2),
            ]
            .into(),
            vrm0: false,
            rest: vec![],
        };
        rig.rest = rig.worlds(&base);
        let mut end = t(Vec3::new(1., 2., 3.));
        end.q = Quat::from_rotation_y(1.);
        let c = Clip {
            root: vec![],
            automatic: None,
            body: vec![],
            preset: None,
            duration: 1.,
            rate: 1.,
            tracks: vec![
                (0, vec![base[0], end]),
                (1, vec![base[1], t(-Vec3::Y * 1.25)]),
            ],
        };
        (rig, c)
    }
    #[test]
    fn cycle_and_once_motion() {
        let (_, mut c) = setup();
        c.root = vec![
            Delta::default(),
            Delta {
                p: Vec3::Z,
                q: Quat::from_rotation_y(std::f32::consts::FRAC_PI_2),
            },
        ];
        let two = c.motion(0., 2., false);
        assert!(two.p.distance(Vec3::Z + Vec3::X) < 1e-5);
        let split = c
            .motion(0., 0.9, false)
            .then(c.motion(0.9, 0.2, false))
            .then(c.motion(0.1, 0.9, false));
        assert!(two.p.distance(split.p) < 1e-5);
        assert!(c.motion(0., 2., true).p.distance(Vec3::Z) < 1e-5);
        assert_eq!(c.motion(1., 0.1, true), Delta::default());
    }
    #[test]
    fn unity_sample_reconstructs_body_space() {
        let (r, _) = setup();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.unitymotion");
        let f = serde_json::json!({"root":[0,0,0],"turn":[0,0,0,1],"center":[1,1,0],"body":[0,1,0,0],"hips":[0,0,1],"rotations":[0,-1,0,0]});
        let mut b = f.clone();
        b["root"] = serde_json::json!([2, 0, 0]);
        crate::project::save(
            &path,
            &serde_json::json!({"version":1,"duration":1,"bones":["hips"],"frames":[f,b]}),
        )
        .unwrap();
        let c = crate::animation::load(&path, &r, &serde_json::Value::Null).unwrap();
        assert_eq!(c.motion(0., 1., true).p, -Vec3::X * 2.);
        let mut pose = r.base.clone();
        c.sample(0., &mut pose);
        assert_eq!(pose[0].p, Vec3::new(-1., 1., -1.));
        assert_eq!(pose[0].q, Quat::IDENTITY);
    }
    #[test]
    fn body_curves_override_estimates() {
        let (r, mut c) = setup();
        c.body = vec![
            (Some(Vec3::ZERO), Some(Quat::IDENTITY)),
            (Some(Vec3::X), Some(Quat::from_rotation_y(0.4))),
        ];
        process(
            &mut c,
            &r,
            Options {
                original_rotation: false,
                bake_rotation: false,
                bake_y: false,
                height: Height::Center,
                ..Default::default()
            },
        );
        let delta = c.motion(0., 1., true);
        assert_eq!(delta.p, Vec3::X);
        assert!((yaw(delta.q) - 0.4).abs() < 1e-5);
    }
    #[test]
    fn separate_channels() {
        let (r, mut c) = setup();
        process(
            &mut c,
            &r,
            Options {
                original_xz: true,
                bake_y: false,
                bake_rotation: false,
                offset: 0.1,
                ..Default::default()
            },
        );
        let mut p = r.base.clone();
        c.sample(1., &mut p);
        assert!(p[0].p.distance(Vec3::Y * 1.35) < 1e-5);
        assert!(p[0].q.angle_between(Quat::IDENTITY) < 1e-4);
        assert!((r.worlds(&p)[1].w_axis.y - 0.1).abs() < 1e-5);
    }
    #[test]
    fn baked_and_looped() {
        for loop_pose in [true, false] {
            let (r, mut c) = setup();
            let expected = if loop_pose {
                r.base[0]
            } else {
                c.tracks[0].1[1]
            };
            process(
                &mut c,
                &r,
                Options {
                    bake_xz: true,
                    original_xz: true,
                    height: Height::Original,
                    loop_pose,
                    ..Default::default()
                },
            );
            let mut p = r.base.clone();
            c.sample(1., &mut p);
            assert!(p[0].p.distance(expected.p) < 1e-5);
            assert!(p[0].q.angle_between(expected.q) < 1e-4);
        }
    }
    #[test]
    fn bundled_import() {
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
        let avatar = crate::avatar::load(&assets.join("models/alma.vrm")).unwrap();
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("body.anim"),
            r#"AnimationClip:
  m_SampleRate: 30
  m_FloatCurves:
    - attribute: RootT.y
      curve:
        m_Curve:
          - {time: 0, value: 1}
          - {time: 1, value: 1.1}
"#,
        )
        .unwrap();
        let fbx = "Idle.fbx";
        std::fs::copy(assets.join("animations/idle").join(fbx), dir.path().join(fbx)).unwrap();
        for name in ["body.anim", fbx] {
            let path = dir.path().join(name);
            crate::project::save(&file(&path), &Options::default()).unwrap();
            let clip =
                crate::animation::load(&path, &avatar.rig, &serde_json::Value::Null).unwrap();
            assert_eq!(clip.preset.is_some(), name.ends_with(".anim"));
            assert!(
                clip.tracks
                    .iter()
                    .all(|(_, keys)| keys.iter().all(|t| t.matrix().is_finite()))
            );
        }
    }
}
