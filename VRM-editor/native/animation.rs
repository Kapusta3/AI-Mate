use crate::avatar::{Rig, Transform};
use anyhow::{Context, Result, ensure};
use glam::{Quat, Vec3, Vec4};
use serde::Deserialize;
use serde_json::Value;
use std::{collections::HashMap, fs, path::Path, sync::LazyLock};

pub struct Clip {
    pub root: Vec<crate::root_motion::Delta>,
    pub automatic: Option<std::sync::Arc<Clip>>,
    pub body: Vec<(Option<Vec3>, Option<Quat>)>,
    pub preset: Option<crate::root_motion::Options>,
    pub duration: f32,
    pub(crate) rate: f32,
    pub(crate) tracks: Vec<(usize, Vec<Transform>)>,
}
impl Clip {
    pub fn sample(&self, time: f32, pose: &mut [Transform]) {
        let f = time.clamp(0., self.duration) * self.rate;
        for (node, keys) in &self.tracks {
            let i = (f as usize).min(keys.len() - 1);
            let a = keys[i];
            let b = keys[(i + 1).min(keys.len() - 1)];
            let t = f.fract();
            pose[*node].q = a.q.slerp(b.q, t);
            pose[*node].p = a.p.lerp(b.p, t);
        }
    }
}
fn fbx_q(q: ufbx::Quat) -> Quat {
    Quat::from_xyzw(q.x as f32, q.y as f32, q.z as f32, q.w as f32).normalize()
}
fn mixamo(name: &str) -> Option<String> {
    let s = name.rsplit('|').next()?.replace(':', "");
    let s = s.strip_prefix("mixamorig").unwrap_or(&s);
    if let Some(b) = match s {
        "Hips" => Some("hips"),
        "Spine" => Some("spine"),
        "Spine1" => Some("chest"),
        "Spine2" => Some("upperChest"),
        "Neck" => Some("neck"),
        "Head" => Some("head"),
        _ => None,
    } {
        return Some(b.into());
    }
    let (side, rest) = if let Some(b) = s.strip_prefix("Left") {
        ("left", b)
    } else {
        ("right", s.strip_prefix("Right")?)
    };
    let limb = match rest {
        "UpLeg" => "UpperLeg",
        "Leg" => "LowerLeg",
        "Foot" => "Foot",
        "ToeBase" => "Toes",
        "Shoulder" => "Shoulder",
        "Arm" => "UpperArm",
        "ForeArm" => "LowerArm",
        "Hand" => "Hand",
        other => {
            let finger = other.strip_prefix("Hand")?;
            let (f, n) = finger.split_at_checked(finger.len().checked_sub(1)?)?;
            let part = match (f, n) {
                ("Thumb", "1") => "Metacarpal",
                ("Thumb", "2") | (_, "1") => "Proximal",
                (_, "2") => "Intermediate",
                (_, "3") => "Distal",
                _ => return None,
            };
            return Some(format!(
                "{side}{}{part}",
                if f == "Pinky" { "Little" } else { f }
            ));
        }
    };
    Some(format!("{side}{limb}"))
}
fn layout(duration: f32, fps: f32) -> Result<(usize, f32)> {
    ensure!(
        duration.is_finite() && duration > 0. && duration <= 3600.,
        "Недопустимая длительность клипа"
    );
    let n = (duration * fps.clamp(10., 60.)).ceil() as usize;
    Ok((n + 1, n as f32 / duration))
}
fn fbx(path: &Path, rig: &Rig) -> Result<Clip> {
    let data = fs::read(path)?;
    let scene =
        ufbx::load_memory(&data, Default::default()).map_err(|e| anyhow::anyhow!("{e:?}"))?;
    let stack = scene
        .anim_stacks
        .iter()
        .find(|s| s.element.name.as_ref() == "mixamo.com")
        .or_else(|| scene.anim_stacks.first())
        .context("FBX без анимации")?;
    let duration = (stack.time_end - stack.time_begin) as f32;
    let (n, rate) = layout(duration, 30.)?;
    let mut tracks = vec![];
    for node in &scene.nodes {
        // Only opt-in clips carry baked skirt chains in the target rig's rest pose.
        let name = node.element.name.as_ref();
        let skirt = stack.element.name.as_ref() == "AIMate.BakedSkirt"
            && name.starts_with("S_Skirt") && name != "S_Skirt_Root";
        let bone = mixamo(name);
        let hair = name.strip_prefix("AIMateHair_").filter(|_| {
            stack.element.name.as_ref() == "AIMate.BakedSkirt"
        });
        let target = if let Some(strand) = hair {
            rig.names.get(strand).filter(|&&node| {
                std::iter::successors(Some(node), |&n| rig.parents[n])
                    .any(|n| Some(&n) == rig.names.get("Head (Hair)"))
            })
        } else if skirt {
            rig.names.get(name)
        } else {
            bone.as_ref().and_then(|b| rig.human.get(b))
        };
        let Some(&i) = target else { continue };
        let rest = fbx_q(ufbx::matrix_to_transform(&node.node_to_world).rotation);
        let parent = node.parent.as_ref().map_or(Quat::IDENTITY, |p| {
            fbx_q(ufbx::matrix_to_transform(&p.node_to_world).rotation)
        });
        let height = node.local_transform.translation.y.abs() as f32;
        let ratio = rig.rest[i].w_axis.y.abs() / height.max(0.001);
        let mut keys = Vec::with_capacity(n);
        for k in 0..n {
            let t =
                node.evaluate_transform(&stack.anim, stack.time_begin + (k as f32 / rate) as f64);
            let mut q = parent * fbx_q(t.rotation) * rest.inverse();
            if rig.vrm0 {
                q = Quat::from_xyzw(-q.x, q.y, -q.z, q.w);
            }
            let mut pose = rig.base[i];
            pose.q = rig.normalized_rotation(i, q);
            if bone.as_deref() == Some("hips") {
                let v = t.translation;
                let orig = node.local_transform.translation;
                let mut d = Vec3::new(
                    (v.x - orig.x) as f32,
                    (v.y - orig.y) as f32,
                    (v.z - orig.z) as f32,
                ) * ratio;
                if rig.vrm0 {
                    d.x = -d.x;
                    d.z = -d.z;
                }
                pose.p += d;
            }
            keys.push(pose);
        }
        tracks.push((i, keys));
    }
    ensure!(!tracks.is_empty(), "Не найдены совместимые кости FBX");
    Ok(Clip {
        root: vec![],
        automatic: None,
        body: vec![],
        preset: None,
        tracks,
        duration,
        rate,
    })
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct Animation {
    #[serde(rename = "aiMateRetarget")]
    retarget: Option<Retarget>,
    #[serde(rename = "m_RotationCurves")]
    rotation: Vec<Curve>,
    #[serde(rename = "m_PositionCurves")]
    position: Vec<Curve>,
    #[serde(rename = "m_FloatCurves")]
    floats: Vec<Curve>,
    #[serde(rename = "m_SampleRate")]
    fps: f32,
    #[serde(rename = "m_AnimationClipSettings")]
    settings: Settings,
}
#[derive(Deserialize)]
struct Retarget {
    // Source hip position in Unity coordinates and rest height in model space.
    hips: Vec3,
    height: f32,
}
#[derive(Default, Deserialize)]
#[serde(default)]
struct Settings {
    #[serde(rename = "m_LoopBlend")]
    loopblend: i32,
    #[serde(rename = "m_LoopBlendOrientation")]
    loopblendorientation: i32,
    #[serde(rename = "m_LoopBlendPositionY")]
    loopblendpositiony: i32,
    #[serde(rename = "m_LoopBlendPositionXZ")]
    loopblendpositionxz: i32,
    #[serde(rename = "m_KeepOriginalOrientation")]
    keeporiginalorientation: i32,
    #[serde(rename = "m_KeepOriginalPositionY")]
    keeporiginalpositiony: i32,
    #[serde(rename = "m_KeepOriginalPositionXZ")]
    keeporiginalpositionxz: i32,
    #[serde(rename = "m_HeightFromFeet")]
    heightfromfeet: i32,
    #[serde(rename = "m_OrientationOffsetY")]
    orientationoffsety: f32,
    #[serde(rename = "m_Level")]
    level: f32,
    #[serde(rename = "m_StartTime")]
    start: f32,
    #[serde(rename = "m_StopTime")]
    stop: f32,
}
#[derive(Default, Deserialize)]
#[serde(default)]
struct Curve {
    path: String,
    #[serde(rename = "humanoidBone")]
    humanoid_bone: Option<String>,
    attribute: String,
    curve: Keys,
}
#[derive(Default, Deserialize)]
struct Keys {
    #[serde(rename = "m_Curve", default)]
    keys: Vec<Key>,
}
#[derive(Deserialize)]
struct Key {
    time: f32,
    value: serde_yaml::Value,
    #[serde(rename = "inSlope", default)]
    left: serde_yaml::Value,
    #[serde(rename = "outSlope", default)]
    right: serde_yaml::Value,
}
fn number(v: &serde_yaml::Value) -> f32 {
    v.as_f64()
        .or_else(|| v.as_str()?.parse().ok())
        .unwrap_or(0.) as f32
}
fn vector(v: &serde_yaml::Value) -> Vec4 {
    if v.is_mapping() {
        Vec4::from_array(["x", "y", "z", "w"].map(|k| number(&v[k])))
    } else {
        Vec4::splat(number(v))
    }
}
struct Keyframe {
    t: f32,
    v: Vec4,
    left: Vec4,
    right: Vec4,
}
fn keys(c: &Curve) -> Vec<Keyframe> {
    c.curve
        .keys
        .iter()
        .map(|k| Keyframe {
            t: k.time,
            v: vector(&k.value),
            left: vector(&k.left),
            right: vector(&k.right),
        })
        .collect()
}
fn sample(k: &[Keyframe], t: f32) -> Vec4 {
    let next = k.partition_point(|x| x.t <= t);
    if next == 0 {
        return k[0].v;
    }
    let a = &k[next - 1];
    let Some(b) = k.get(next) else { return a.v };
    let d = b.t - a.t;
    if d <= 0. || !a.right.is_finite() || !b.left.is_finite() {
        return a.v;
    }
    let s = (t - a.t) / d;
    let ss = s * s;
    let sss = ss * s;
    a.v * (2. * sss - 3. * ss + 1.)
        + a.right * ((sss - 2. * ss + s) * d)
        + b.v * (3. * ss - 2. * sss)
        + b.left * ((sss - ss) * d)
}
static MUSCLES: LazyLock<HashMap<String, Value>> =
    LazyLock::new(|| serde_json::from_str(include_str!("muscles.json")).unwrap());
fn unity(path: &Path, rig: &Rig, config: &Value) -> Result<Clip> {
    let source = fs::read_to_string(path)?;
    let start = source
        .find("AnimationClip:")
        .context("Текстовый Unity AnimationClip")?;
    #[derive(Deserialize)]
    struct Doc {
        #[serde(rename = "AnimationClip")]
        clip: Animation,
    }
    let clip = serde_yaml::from_str::<Doc>(&source[start..])?.clip;
    let end = clip
        .rotation
        .iter()
        .chain(&clip.position)
        .chain(&clip.floats)
        .filter_map(|c| c.curve.keys.last())
        .map(|k| k.time)
        .fold(0., f32::max);
    let start = clip.settings.start;
    let duration = (if clip.settings.stop > start {
        clip.settings.stop
    } else {
        end
    } - start)
        .max(1. / 60.);
    let (n, rate) = layout(duration, clip.fps)?;
    let mut tracks: HashMap<usize, Vec<Transform>> = HashMap::new();
    let mut body = Vec::new();
    let mirror_z = match config["unityAxis"].as_str() {
        Some("x") => false,
        Some("z") => true,
        _ => rig.vrm0,
    };
    if let Some(source) = &clip.retarget {
        ensure!(
            source.hips.is_finite() && source.height.is_finite() && source.height > 0.,
            "Неверная исходная поза для переноса анимации"
        );
    }
    let mirror = if mirror_z {
        Vec3::new(1., 1., -1.)
    } else {
        Vec3::new(-1., 1., 1.)
    };
    for (rotation, curves) in [(true, &clip.rotation), (false, &clip.position)] {
        for c in curves {
            let node = if clip.retarget.is_some() {
                c.humanoid_bone
                    .as_ref()
                    .and_then(|bone| rig.human.get(bone))
            } else {
                rig.names
                    .get(c.path.rsplit('/').next().unwrap_or(""))
                    .filter(|i| rig.human.values().any(|b| b == *i))
            };
            let Some(&i) = node else {
                continue;
            };
            if !rotation && rig.human.get("hips") != Some(&i) {
                continue;
            }
            let curve = keys(c);
            if curve.is_empty() {
                continue;
            }
            let hip_motion = clip.retarget.as_ref().filter(|_| !rotation).map(|source| {
                let inv_parent = rig.parents[i]
                    .map_or(glam::Mat4::IDENTITY, |parent| rig.rest[parent].inverse());
                let scale = rig.rest[i].w_axis.y.abs() / source.height;
                (
                    source.hips,
                    inv_parent * glam::Mat4::from_scale(mirror * scale),
                )
            });
            let frames = tracks.entry(i).or_insert_with(|| vec![rig.base[i]; n]);
            for (k, p) in frames.iter_mut().enumerate() {
                let v = sample(&curve, start + k as f32 / rate);
                if rotation {
                    let xyz = -mirror * v.truncate();
                    let q = Quat::from_xyzw(xyz.x, xyz.y, xyz.z, v.w);
                    if q.length_squared() > 1e-10 {
                        let q = q.normalize();
                        p.q = if clip.retarget.is_some() {
                            rig.normalized_rotation(i, q).normalize()
                        } else {
                            q
                        };
                    }
                } else if let Some((rest, motion)) = hip_motion {
                    p.p = rig.base[i].p + motion.transform_vector3(v.truncate() - rest);
                } else {
                    p.p = mirror * v.truncate();
                }
            }
        }
    }
    if tracks.is_empty() {
        let mut curves: Vec<_> = clip
            .floats
            .iter()
            .filter_map(|c| Some((c, MUSCLES.get(&c.attribute)?)))
            .collect();
        curves.sort_by_key(|(_, m)| m["order"].as_i64().unwrap_or(0));
        for (c, m) in curves {
            let Some(&i) = m["bone"].as_str().and_then(|b| rig.human.get(b)) else {
                continue;
            };
            let curve = keys(c);
            if curve.is_empty() {
                continue;
            }
            let flip = config["muscleFlip"]
                .as_array()
                .is_some_and(|v| v.iter().any(|v| v == &c.attribute));
            let sign = if flip { -1. } else { 1. };
            let scale = config["muscleScale"][&c.attribute].as_f64().unwrap_or(1.) as f32;
            let axis: Vec3 = serde_json::from_value(m["axis"].clone())?;
            let axis = if rig.vrm0 {
                Vec3::new(-axis.x, axis.y, -axis.z)
            } else {
                axis
            };
            let extreme = curve
                .iter()
                .map(|k| k.v.x)
                .max_by(|a, b| a.abs().total_cmp(&b.abs()))
                .unwrap_or(-1.);
            let frames = tracks.entry(i).or_insert_with(|| vec![rig.base[i]; n]);
            for (k, p) in frames.iter_mut().enumerate() {
                let mut v = sample(&curve, start + k as f32 / rate).x * sign;
                let range = if m["bend"] == true {
                    v *= extreme.signum();
                    if v > 0. {
                        m["flexMax"].as_f64()
                    } else {
                        m["extMax"].as_f64()
                    }
                } else if v >= 0. {
                    m["max"].as_f64()
                } else {
                    m["min"].as_f64().map(f64::abs)
                };
                let delta = Quat::from_axis_angle(
                    axis,
                    (v * scale * range.unwrap_or(0.) as f32).to_radians(),
                );
                p.q = p.q * (rig.base[i].q.inverse() * rig.normalized_rotation(i, delta));
            }
        }
        if let Some(&hip) = rig.human.get("hips") {
            let root: HashMap<_, _> = clip
                .floats
                .iter()
                .filter(|c| c.attribute.starts_with("Root") && !c.curve.keys.is_empty())
                .map(|c| (c.attribute.as_str(), keys(c)))
                .collect();
            if !root.is_empty() {
                let frames = tracks.entry(hip).or_insert_with(|| vec![rig.base[hip]; n]);
                for (k, p) in frames.iter_mut().enumerate() {
                    let t = start + k as f32 / rate;
                    let get = |s: &str, d: f32| root.get(s).map_or(d, |c| sample(c, t).x);
                    let mut orientation = None;
                    let mut center = None;
                    if root.contains_key("RootQ.w") {
                        let q = Quat::from_xyzw(
                            get("RootQ.x", 0.) * if rig.vrm0 { -1. } else { 1. },
                            -get("RootQ.y", 0.),
                            get("RootQ.z", 0.) * if rig.vrm0 { 1. } else { -1. },
                            get("RootQ.w", 1.),
                        )
                        .normalize();
                        p.q = rig.normalized_rotation(hip, q);
                        orientation = Some(q);
                    }
                    if root.keys().any(|k| k.starts_with("RootT.")) {
                        let xz = if config["rootMotionXZ"] == false {
                            0.
                        } else {
                            1.
                        };
                        let h = rig.rest[hip].w_axis.y;
                        let translation = Vec3::new(
                            get("RootT.x", 0.) * if rig.vrm0 { 1. } else { -1. },
                            get("RootT.y", 1.) - 1.,
                            get("RootT.z", 0.) * if rig.vrm0 { -1. } else { 1. },
                        ) * h;
                        center = Some(translation);
                        p.p += translation * Vec3::new(xz, 1., xz);
                    }
                    body.push((center, orientation));
                }
            }
        }
    }
    ensure!(!tracks.is_empty(), "У клипа нет подходящих костей");
    use crate::root_motion::{Height, Options};
    let s = clip.settings;
    Ok(Clip {
        root: vec![],
        automatic: None,
        body,
        preset: Some(Options {
            bake_rotation: s.loopblendorientation != 0,
            original_rotation: s.keeporiginalorientation != 0,
            angle: s.orientationoffsety,
            bake_y: s.loopblendpositiony != 0,
            height: if s.keeporiginalpositiony != 0 {
                Height::Original
            } else if s.heightfromfeet != 0 {
                Height::Feet
            } else {
                Height::Center
            },
            offset: s.level,
            bake_xz: s.loopblendpositionxz != 0,
            original_xz: s.keeporiginalpositionxz != 0,
            loop_pose: s.loopblend != 0,
        }),
        tracks: tracks.into_iter().collect(),
        duration,
        rate,
    })
}
pub fn load(path: &Path, rig: &Rig, config: &Value) -> Result<Clip> {
    let mode = crate::ground::Mode::load(path).unwrap_or_default();
    if path.extension().is_some_and(|s| s.eq_ignore_ascii_case("unitymotion")) {
        let mut clip = crate::unity_motion::load(path, rig)?;
        crate::ground::align(mode, &mut clip, rig, 0.);
        return Ok(clip);
    }
    let file = crate::root_motion::file(path);
    let options: Option<crate::root_motion::Options> = if file.try_exists()? {
        serde_json::from_slice(&fs::read(file)?)?
    } else {
        None
    };
    let mut config = config.clone();
    if options.is_some() && config.is_object() {
        config["rootMotionXZ"] = Value::Bool(true);
    }
    let mut clip = if path
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("fbx"))
    {
        fbx(path, rig)
    } else {
        unity(path, rig, &config)
    }?;
    if let Some(opt) = options {
        crate::root_motion::process(&mut clip, rig, opt);
        crate::ground::align(mode, &mut clip, rig, opt.offset);
        return Ok(clip);
    }
    let mut motion = Clip {
        duration: clip.duration,
        rate: clip.rate,
        preset: clip.preset,
        tracks: clip.tracks.clone(),
        body: std::mem::take(&mut clip.body),
        root: vec![],
        automatic: None,
    };
    let mut opt = clip.preset.unwrap_or(crate::root_motion::Options {
        bake_rotation: false,
        original_rotation: false,
        ..Default::default()
    });
    // For a planted gesture the pelvis sways, but the actor stays on its marks.
    if mode == crate::ground::Mode::Plant {
        opt.bake_rotation = true;
        opt.bake_xz = true;
        opt.bake_y = true;
    }
    crate::root_motion::process(&mut motion, rig, opt);
    crate::ground::align(mode, &mut motion, rig, opt.offset);
    clip.automatic = Some(std::sync::Arc::new(motion));
    crate::ground::align(mode, &mut clip, rig, 0.);
    Ok(clip)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn perch_clips_preserve_height_and_timing() -> Result<()> {
        let project = Path::new(env!("CARGO_MANIFEST_DIR"));
        let avatar = crate::avatar::load(&project.join("assets/models/inka.vrm"))?;
        let rig = &avatar.rig;
        for (name, duration) in [("drag-animation/assets/floating", 4.8),
            ("sit-on-edge/assets/portal_disappear", 2.0),
            ("sit-on-edge/assets/portal_appear", 2.0),
            ("sit-on-edge/assets/perch_down", 3.0)] {
            let clip = load(&project.join(format!("mods/{name}.fbx")), rig, &Value::Null)?;
            assert!((clip.duration-duration).abs() < 0.01, "{name}");
            assert!(clip.root.iter().all(|d| d.p.length() < 0.001 && d.q.is_near_identity()));
            let y = |t, bone: &str| {
                let mut pose = rig.base.clone();
                clip.sample(t, &mut pose);
                rig.worlds(&pose)[rig.human[bone]].w_axis.y
            };
            if name.contains("portal") {
                let hidden = if name.ends_with("disappear") { duration } else { 0. };
                assert!(y(hidden, "head") < -0.3 && y(duration-hidden, "head") > 0.9, "{name}");
            } else if name.ends_with("floating") {
                assert!((0.6..0.95).contains(&y(0., "hips")));
                assert!(y(0., "leftHand") < y(0., "head"));
            } else {
                assert!(y(0., "hips") - y(duration, "hips") > 0.25);
            }
        }
        Ok(())
    }

    #[test]
    fn nayu_clips_drive_inka_limbs_without_root_drift() -> Result<()> {
        let project = Path::new(env!("CARGO_MANIFEST_DIR"));
        let avatar = crate::avatar::load(&project.join("assets/models/inka.vrm"))?;
        let rig = &avatar.rig;
        for (folder, prefix, expected) in [("idle-variations", "idle_", 8), ("sit-on-edge", "sit_", 25)] {
            let mut count = 0;
            for entry in fs::read_dir(project.join("mods").join(folder).join("assets"))? {
                let path = entry?.path();
                if !path.file_name().unwrap().to_string_lossy().starts_with(prefix)
                    || !path.extension().is_some_and(|s| s == "fbx") { continue; }
                let raw = load(&path, rig, &Value::Null)?;
                let clip = raw.automatic.as_deref().unwrap_or(&raw);
                for bone in ["hips", "leftUpperArm", "rightUpperArm", "leftUpperLeg", "rightUpperLeg"] {
                    let (_, keys) = clip.tracks.iter().find(|(i, _)| *i == rig.human[bone]).context(bone)?;
                    assert!(keys.iter().all(|t| t.q.is_normalized() && t.p.is_finite()), "{path:?} {bone}");
                }
                let mut pose = rig.base.clone();
                clip.sample(clip.duration * 0.5, &mut pose);
                let w = rig.worlds(&pose);
                let hips = w[rig.human["hips"]].w_axis.y;
                let height = rig.rest[rig.human["hips"]].w_axis.y;
                println!("{path:?}: hips {:.2}", hips/height);
                if prefix == "sit_" {
                    assert!((0.3..0.8).contains(&(hips/height)), "{path:?}");
                    assert!(clip.root.iter().all(|d| d.p.length() < 0.001 && d.q.is_near_identity()));
                }
                count += 1;
            }
            assert_eq!(count, expected);
        }
        Ok(())
    }

    #[test]
    fn landing_animation_keeps_vertical_motion_in_the_pose() -> Result<()> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let avatar = crate::avatar::load(&root.join("assets/models/inka.vrm"))?;
        let path = root.join("mods/sit-on-edge/assets/Getting Up.anim");
        let clip = load(&path, &avatar.rig, &Value::Null)?.automatic.unwrap();
        assert!(clip.root.len() > 1);
        assert!(clip.root.iter().all(|sample| sample.p.y.abs() < 1e-6));
        let hip = avatar.rig.human["hips"];
        let poses = &clip.tracks.iter().find(|(bone, _)| *bone == hip).unwrap().1;
        assert!((poses.first().unwrap().p.y - poses.last().unwrap().p.y).abs() > 0.01);
        Ok(())
    }

    #[test]
    fn moving_clip_keeps_ground_contact_and_root_trajectory() -> Result<()> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let avatar = crate::avatar::load(&root.join("assets/models/inka.vrm"))?;
        let rig = &avatar.rig;
        let mut pose = rig.base.clone();
        let indices: Vec<_> = ["leftFoot", "rightFoot", "leftToes", "rightToes"]
            .iter().filter_map(|k| rig.human.get(*k).copied()).collect();
        let floor = |w: &[glam::Mat4]| indices.iter().map(|&i| w[i].w_axis.y).reduce(f32::min).unwrap();
        // Exercise automatic contact independently of the user's import settings.
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("Take Selfie.fbx");
        fs::copy(root.join("mods/idle-variations/assets/[ready] Take Selfie.fbx"), &path)?;
        let clip = load(&path, rig, &Value::Null)?.automatic.unwrap();
        let mut contacts = 0;
        let mut distance = 0.;
        let mut previous = Vec3::ZERO;
        for k in 0..clip.root.len() {
            let time = k as f32 / clip.rate;
            clip.sample(time, &mut pose);
            let position = clip.motion(0., time, true).p;
            distance += position.distance(previous);
            previous = position;
            let gap = floor(&rig.worlds(&pose)) - floor(&rig.rest) + position.y;
            assert!(gap >= -0.002);
            contacts += usize::from(gap.abs() < 0.002);
        }
        assert!(contacts * 4 > clip.root.len() * 3);
        // The loop travels about 46 cm and returns to its starting point.
        assert!((0.40..0.52).contains(&distance), "distance: {distance}");
        assert!(clip.motion(0., clip.duration, true).p.length() < 0.002);
        Ok(())
    }

    #[test]
    fn planted_idle_holds_both_feet_with_root_motion() -> Result<()> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("Idle.fbx");
        fs::copy(root.join("assets/animations/idle/Idle.fbx"), &path)?;
        crate::ground::Mode::Plant.save(&path)?;
        let avatar = crate::avatar::load(&root.join("assets/models/inka.vrm"))?;
        let rig = &avatar.rig;
        let idle = load(&path, rig, &Value::Null)?;
        let clip = idle.automatic.as_ref().unwrap();
        let mut pose = rig.base.clone();
        clip.sample(0., &mut pose);
        let first = rig.worlds(&pose);
        for k in 0..clip.root.len() {
            let time = k as f32 / clip.rate;
            clip.sample(time, &mut pose);
            let world = rig.worlds(&pose);
            for name in ["leftFoot", "rightFoot"] {
                let i = rig.human[name];
                let pos = world[i].w_axis.truncate();
                assert!((pos.y - rig.rest[i].w_axis.y).abs() < 0.002, "{name} frame {k} height {pos:?}");
                assert!(pos.distance(first[i].w_axis.truncate()) < 0.002, "{name} frame {k} drift {pos:?}");
            }
        }
        Ok(())
    }

    #[test]
    fn seated_clips_retarget_legs_and_hip_height() -> Result<()> {
        let project = Path::new(env!("CARGO_MANIFEST_DIR"));
        let models = ["alma", "inka", "eku", "salt", "lia", "putin"]
            .into_iter()
            .map(|name| crate::avatar::load(&project.join(format!("assets/models/{name}.vrm"))))
            .collect::<Result<Vec<_>>>()?;
        for directory in ["sit-on-edge", "double-click-reaction"] {
            for entry in fs::read_dir(project.join(format!("mods/{directory}/assets")))? {
                let path = entry?.path();
                if !path
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("Seated ")
                    || path.extension().is_none_or(|ext| ext != "anim")
                {
                    continue;
                }
                let mut source_drop = None;
                for model in &models {
                    let rig = &model.rig;
                    let clip = load(&path, rig, &Value::Null)?;
                    let mut pose = rig.base.clone();
                    clip.sample(0., &mut pose);
                    for bone in [
                        "leftUpperLeg",
                        "leftLowerLeg",
                        "rightUpperLeg",
                        "rightLowerLeg",
                    ] {
                        let node = rig.human[bone];
                        assert!(
                            pose[node].q.angle_between(rig.base[node].q) > 0.1,
                            "{} has no seated rotation for {bone}",
                            path.display()
                        );
                    }
                    let hips = rig.human["hips"];
                    let height = rig.rest[hips].w_axis.y;
                    let drop = (height - rig.worlds(&pose)[hips].w_axis.y) / height;
                    let expected = *source_drop.get_or_insert(drop);
                    assert!(
                        (drop - expected).abs() < 1e-4,
                        "{}: hip drop {drop}",
                        path.display()
                    );
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod baked_skirt_tests {
    use super::*;
    #[test]
    fn baked_skirt_survives_springs_and_releases_on_clip_change() -> Result<()> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let file = root.join("mods/idle-variations/assets/[ready]Boredom.fbx");
        let model = root.join("assets/models/inka.vrm");
        let avatar = crate::avatar::load(&model)?;
        let rig = &avatar.rig;
        let clip = load(&file, rig, &Value::Null)?;
        let skirt: std::collections::HashSet<_> = rig.names.iter()
            .filter(|(name, _)| name.starts_with("S_Skirt") && name.as_str() != "S_Skirt_Root")
            .map(|(_, &node)| node).collect();
        assert_eq!(skirt.len(), 44);
        let mut state = crate::secondary::SpringState::default();
        for c in [&clip, clip.automatic.as_deref().unwrap()] {
            for &i in &skirt {
                assert!(c.tracks.iter().any(|(node, _)| *node == i));
            }
            for frame in 0..=695 {
                let mut pose = rig.base.clone();
                c.sample(frame as f32 / 60., &mut pose);
                let before = pose.clone();
                crate::secondary::simulate(rig, &avatar.springs, Some(c), &mut state, &mut pose, 1. / 60.);
                for &i in &skirt {
                    assert!(pose[i].q.is_finite() && pose[i].q == before[i].q);
                    assert!(!state.joints.contains_key(&i));
                }
                let front = rig.names["S_Skirt.001_Const_L"];
                if frame == 180 {
                    assert!(pose[front].q.angle_between(rig.base[front].q) > 1.5);
                } else if frame == 695 {
                    assert!(pose[front].q.angle_between(rig.base[front].q) < 0.001);
                }
            }
        }
        assert!(!state.joints.is_empty());
        let mut pose = rig.base.clone();
        crate::secondary::simulate(rig, &avatar.springs, None, &mut state, &mut pose, 1. / 60.);
        assert!(skirt.iter().any(|i| state.joints.contains_key(i)));
        Ok(())
    }
}
