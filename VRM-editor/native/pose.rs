use crate::avatar::{Rig, Transform};
use glam::{EulerRot, Mat4, Quat, Vec2, Vec3};

use std::collections::HashMap;

pub struct CursorView {
    pub origin: Vec2,
    pub size: Vec2,
    pub projection: Mat4,
    pub camera_rotation: Quat,
}

fn bone_matrix(rig: &Rig, pose: &[Transform], mut node: Option<usize>) -> Mat4 {
    let mut matrix = Mat4::IDENTITY;
    while let Some(i) = node {
        matrix = pose[i].matrix() * matrix;
        node = rig.parents[i];
    }
    matrix
}

fn rotate_in_camera_axes(
    rig: &Rig,
    pose: &mut [Transform],
    bone: usize,
    model: Mat4,
    camera: Quat,
    angles: Vec3,
) {
    let parent = model * bone_matrix(rig, pose, rig.parents[bone]);
    let determinant = parent.determinant();
    if determinant == 0. || !determinant.is_finite() {
        return;
    }
    let rotation = Quat::from_euler(EulerRot::YXZ, angles.y, angles.x, angles.z);
    let (axis, angle) = rotation.to_axis_angle();
    // Rotation axes change handedness under a mirrored parent transform.
    let axis = parent
        .inverse()
        .transform_vector3(camera * axis * determinant.signum())
        .normalize_or_zero();
    if axis != Vec3::ZERO {
        pose[bone].q = (Quat::from_axis_angle(axis, angle) * pose[bone].q).normalize();
    }
}

#[derive(Default, serde::Deserialize)]
pub struct Placement {
    #[serde(default)]
    pub during_drag: bool,
    pub position: Option<[i32; 2]>,
    pub input_bottom: Option<i32>,
    pub occlusion: Option<[f32; 4]>,
    pub surface: Option<SurfaceAnchor>,
    #[serde(default)]
    pub topmost: bool,
}

#[derive(serde::Deserialize)]
pub struct SurfaceAnchor {
    pub id: isize,
    pub left: i32,
    pub edge: i32,
}

#[derive(serde::Deserialize)]
pub struct Aim {
    bone: String,
    child: String,
    direction: [f32; 3],
    weight: f32,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum Sprite {
    Heart,
    CallMark,
}

#[derive(serde::Deserialize)]
pub struct Polygon {
    points: Vec<[f32; 2]>,
    rgba: [u8; 4],
    sprite: Option<Sprite>,
}

impl Polygon {
    pub fn paint(&self, ui: &eframe::egui::Ui, origin: eframe::egui::Pos2, scale: f32) {
        use eframe::egui::{Color32, Shape, Stroke, vec2};
        let [r, g, b, a] = self.rgba;
        let points: Vec<_> = self
            .points
            .iter()
            .map(|[x, y]| origin + vec2(*x, *y) * scale)
            .collect();
        if let Some(sprite) = &self.sprite {
            let (name, bytes): (&str, &[u8]) = match sprite {
                Sprite::Heart => ("heart", include_bytes!("../mods/head-pat/heart.png")),
                Sprite::CallMark => ("call_mark", include_bytes!("../mods/double-click-reaction/call_mark.png")),
            };
            let key = eframe::egui::Id::new(("pose_sprite", name));
            let texture = ui.ctx().data(|d| d.get_temp::<eframe::egui::TextureHandle>(key))
                .unwrap_or_else(|| {
                    let pixels = image::load_from_memory(bytes).expect("bundled PNG").to_rgba8();
                    let image = eframe::egui::ColorImage::from_rgba_unmultiplied(
                        [pixels.width() as usize, pixels.height() as usize], &pixels);
                    let handle = ui.ctx().load_texture(name, image, Default::default());
                    ui.ctx().data_mut(|d| d.insert_temp(key, handle.clone()));
                    handle
                });
            let mut mesh = eframe::egui::Mesh::with_texture(texture.id());
            for (pos, uv) in points.into_iter().zip([[0.,0.],[1.,0.],[1.,1.],[0.,1.]]) {
                mesh.vertices.push(eframe::egui::epaint::Vertex {
                    pos, uv: uv.into(), color: Color32::from_rgba_unmultiplied(r,g,b,a),
                });
            }
            mesh.indices.extend([0,1,2,0,2,3]);
            ui.painter().add(Shape::mesh(mesh));
            return;
        }
        ui.painter().add(Shape::convex_polygon(
            points,
            Color32::from_rgba_unmultiplied(r, g, b, a),
            Stroke::NONE,
        ));
    }

    fn valid(&self) -> bool {
        (3..=96).contains(&self.points.len())
            && (self.sprite.is_none() || self.points.len() == 4)
            && self.points.iter().flatten().all(|v| v.abs() < 100000.)
    }
}

#[derive(Default, serde::Deserialize)]
#[serde(default)]
pub struct Layer {
    pub aim: Vec<Aim>,
    pub overlay: Vec<Polygon>,
    pub cursor: Vec<Polygon>,
    pub bones: HashMap<String, [f32; 3]>,
    pub camera: HashMap<String, [f32; 3]>,
    pub expressions: HashMap<String, f32>,
    pub weights: HashMap<String, f32>,
    pub channel: String,
    pub tags: Vec<String>,
    pub transition: Option<f32>,
    pub yaw: f32,
    pub placement: Option<Placement>,
    pub play: Option<String>,
    pub loop_clip: Option<String>,
    pub hold_last: bool,
    pub priority: i32,
    pub fade: f32,
    pub blend_out: f32,
}
impl Layer {
    pub fn valid(&self) -> bool {
        self.aim.iter().all(|aim| {
            (0.0..=1.).contains(&aim.weight) && aim.direction.iter().all(|n| n.abs() <= 1000.)
        }) && self.overlay.iter().chain(&self.cursor).all(Polygon::valid)
            && self
                .bones
                .values()
                .chain(self.camera.values())
                .flatten()
                .all(|n| n.abs() <= 180.)
            && self
                .expressions
                .values()
                .chain(self.weights.values())
                .all(|n| (0.0..=1.).contains(n))
            && self.yaw.abs() <= 360.
            && self.fade.is_finite()
            && self.blend_out.is_finite()
            && self.transition.is_none_or(|v| v.is_finite())
            && self
                .placement
                .as_ref()
                .is_none_or(|p| p.occlusion.is_none_or(|a| a.iter().all(|v| v.is_finite())))
    }

    pub fn apply(
        &self,
        rig: &Rig,
        pose: &mut [Transform],
        model: Mat4,
        camera: Quat,
        expressions: &mut HashMap<String, f32>,
        weight: f32,
    ) {
        for (bone, angles) in &self.bones {
            if let Some(&i) = rig.human.get(bone) {
                let [x, y, z] = angles.map(|v| v.to_radians() * weight);
                pose[i].q *= Quat::from_euler(EulerRot::XYZ, x, y, z);
            }
        }
        for (bone, angles) in &self.camera {
            if let Some(&i) = rig.human.get(bone) {
                rotate_in_camera_axes(
                    rig,
                    pose,
                    i,
                    model,
                    camera,
                    Vec3::from_array(angles.map(f32::to_radians)) * weight,
                );
            }
        }
        // Apply in the supplied order so each child sees the updated parent.
        for aim in &self.aim {
            let (Some(&bone), Some(&child)) = (rig.human.get(&aim.bone), rig.human.get(&aim.child))
            else {
                continue;
            };
            let parent = model * bone_matrix(rig, pose, rig.parents[bone]);
            if parent.determinant().abs() < 1e-10 {
                continue;
            }
            let inverse = parent.inverse();
            let from = bone_matrix(rig, pose, Some(child)).w_axis
                - bone_matrix(rig, pose, Some(bone)).w_axis;
            let Some(from) = (inverse * model * from).truncate().try_normalize() else {
                continue;
            };
            let Some(to) = inverse
                .transform_vector3(camera * Vec3::from_array(aim.direction))
                .try_normalize()
            else {
                continue;
            };
            let turn = Quat::from_rotation_arc(from, to);
            pose[bone].q =
                (Quat::IDENTITY.slerp(turn, aim.weight * weight) * pose[bone].q).normalize();
        }
        for (key, v) in &self.expressions {
            let current = expressions.entry(key.clone()).or_default();
            *current = current.max(*v * weight);
        }
    }
}
