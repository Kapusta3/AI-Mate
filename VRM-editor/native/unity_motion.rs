use crate::{animation::Clip, avatar::Rig, root_motion::Delta};
use anyhow::{Context, Result, ensure};
use glam::{Mat4, Quat, Vec3};
use serde::Deserialize;
use std::path::Path;
#[derive(Deserialize)]
struct Take {
    version: u32,
    duration: f32,
    bones: Vec<String>,
    frames: Vec<Frame>,
}
#[derive(Deserialize)]
struct Frame {
    root: Vec3,
    turn: Quat,
    center: Vec3,
    body: Quat,
    hips: Vec3,
    rotations: Vec<f32>,
}
fn unit(q: Quat) -> Result<Quat> {
    ensure!(
        (q.length_squared() - 1.).abs() < 0.02,
        "Некорректный поворот Unity"
    );
    Ok(q.normalize())
}
pub fn load(path: &Path, rig: &Rig) -> Result<Clip> {
    let take: Take = serde_json::from_slice(&std::fs::read(path)?)?;
    let n = take.frames.len();
    ensure!(
        take.version == 1
            && n >= 2
            && take.duration >= 0.001
            && take.duration <= 3600.
            && (n - 1) as f32 <= take.duration * 121. + 1.,
        "Неверный формат Unity Motion"
    );
    let hip = *rig.human.get("hips").context("Нет hips")?;
    let mut index = vec![None; rig.base.len()];
    let mut tracks = Vec::new();
    for (j, name) in take.bones.iter().enumerate() {
        if let Some(&i) = rig.human.get(name) {
            ensure!(index[i].is_none(), "Повтор кости {name}");
            index[i] = Some((j, tracks.len()));
            tracks.push((i, Vec::with_capacity(n)));
        }
    }
    ensure!(index[hip].is_some(), "Нет hips в Unity Motion");
    let mut root = Vec::with_capacity(n);
    let mut world = vec![Mat4::IDENTITY; rig.base.len()];
    let mirror = if rig.vrm0 {
        Vec3::new(1., 1., -1.)
    } else {
        Vec3::new(-1., 1., 1.)
    };
    for frame in take.frames {
        ensure!(
            frame.rotations.len() == 4 * take.bones.len()
                && frame.root.is_finite()
                && frame.center.is_finite()
                && frame.hips.is_finite(),
            "Неверный кадр Unity"
        );
        let q = unit(frame.turn)?;
        root.push(Delta {
            p: frame.root * Vec3::new(-1., 1., 1.),
            q: Quat::from_xyzw(q.x, -q.y, -q.z, q.w),
        });
        let body = unit(frame.body)?;
        let hips = mirror * (frame.center + body * frame.hips);
        for &i in &rig.order {
            let parent = rig.parents[i].map_or(Mat4::IDENTITY, |p| world[p]);
            let mut local = rig.base[i];
            if let Some((j, track)) = index[i] {
                let q = body * unit(Quat::from_slice(&frame.rotations[j * 4..j * 4 + 4]))?;
                let xyz = -mirror * q.xyz();
                let delta = Quat::from_xyzw(xyz.x, xyz.y, xyz.z, q.w);
                local.q = (parent.to_scale_rotation_translation().1.inverse()
                    * delta
                    * rig.rest[i].to_scale_rotation_translation().1)
                    .normalize();
                if i == hip {
                    local.p = parent.inverse().transform_point3(hips);
                }
                ensure!(local.matrix().is_finite(), "Некорректная кость Unity");
                tracks[track].1.push(local);
            }
            world[i] = parent * local.matrix();
        }
    }
    Ok(Clip {
        root,
        automatic: None,
        body: vec![],
        preset: None,
        duration: take.duration,
        rate: (n - 1) as f32 / take.duration,
        tracks,
    })
}
