use crate::{
    editor_project::FileDrag,
    project::{Object, Project},
    render::{self, Draw, Renderer},
};
use eframe::egui::{self, Color32, CursorIcon, Key, PointerButton, Pos2, Rect, Sense, Stroke, Vec2};
use glam::{Mat4, Quat, Vec3};
use serde_json::{Value, json};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Select,
    Move,
    Rotate,
    Scale,
}
impl Tool {
    pub const ITEMS: [(Self, &'static str, &'static str); 4] = [
        (Self::Select, "Q", "Выбор"),
        (Self::Move, "W", "Перемещение"),
        (Self::Rotate, "E", "Поворот"),
        (Self::Scale, "R", "Масштаб"),
    ];
}
const AXES: [Vec3; 3] = [Vec3::X, Vec3::Y, Vec3::Z];
const COLORS: [Color32; 3] = [
    Color32::from_rgb(240, 110, 125),
    Color32::from_rgb(122, 219, 168),
    Color32::from_rgb(125, 170, 250),
];

/// Animation follows the authored TRS. Invert just that frame's offset when
/// editing the visible pivot, so playback never gets saved into the base pose.
#[derive(Clone, Copy)]
pub struct ModelTransform {
    pub position: [f32; 3],
    pub rotation: [f32; 3],
    parent_inverse: Mat4,
    parent_rotation: Quat,
    offset: Vec3,
    turn: Quat,
}

fn degrees(q: Quat) -> [f32; 3] {
    let (x, y, z) = q.normalize().to_euler(glam::EulerRot::XYZ);
    let [x, y, z] = [x, y, z].map(f32::to_degrees);
    // Keep an upright character's yaw continuous through a quarter turn.
    if x.abs() > 90. && z.abs() > 90. {
        [x - 180. * x.signum(), 180. * y.signum() - y, z - 180. * z.signum()]
    } else {
        [x, y, z]
    }
}

fn orientation(angles: [f32; 3]) -> Quat {
    let [x, y, z] = angles.map(f32::to_radians);
    Quat::from_euler(glam::EulerRot::XYZ, x, y, z)
}

impl ModelTransform {
    pub fn current(p: &Project, o: &Object, draws: &[Draw]) -> Option<Self> {
        if o.kind != "model" || o.file.as_deref().is_some_and(crate::avatar::is_obj) {
            return None;
        }
        let parent = o.parent.as_deref().and_then(|id| p.scene.get(id).ok())
            .map_or(Mat4::IDENTITY, |parent| p.scene.world(parent).0);
        let world = displayed_world(p, o, draws);
        let base = parent * o.matrix();
        if base.determinant().abs() < 1e-10 || !world.is_finite() {
            return None;
        }
        let motion = base.inverse() * world;
        let parent_rotation = parent.to_scale_rotation_translation().1.normalize();
        let turn = motion.to_scale_rotation_translation().1.normalize();
        Some(Self {
            position: world.w_axis.truncate().to_array(),
            rotation: degrees(parent_rotation * orientation(o.rotation) * turn),
            parent_inverse: parent.inverse(),
            parent_rotation,
            offset: motion.w_axis.truncate(),
            turn,
        })
    }

    pub fn edit(&self, o: &Object, key: &str, values: [f32; 3], patch: &mut Value) {
        let mut rotation = orientation(o.rotation);
        let mut scale = o.scale;
        let mut position = self.position;
        match key {
            "position" => position = values,
            "rotation" => {
                rotation = (self.parent_rotation.inverse() * orientation(values) * self.turn.inverse()).normalize();
                patch["rotation"] = json!(degrees(rotation));
            }
            "scale" => {
                scale = values;
                patch["scale"] = json!(values);
            }
            _ => return,
        }
        let pivot = self.parent_inverse.transform_point3(position.into());
        patch["position"] = json!(pivot - rotation * (Vec3::from(scale) * self.offset));
    }
}

struct Gesture {
    id: String,
    tool: Tool,
    axis: Option<usize>,
    direction: Vec2,
    origin: Pos2,
    object: Object,
    model_transform: Option<ModelTransform>,
    group: u64,
    units: f32,
    parent_inverse: Mat4,
    camera_rot: Quat,
    last_position: Option<Pos2>,
}
pub struct Viewport {
    pick: Arc<AtomicUsize>,
    click_pick: Arc<AtomicUsize>,
    click_ids: Option<Vec<String>>,
    gesture: Option<Gesture>,
    sequence: u64,
    pub tool: Tool,
    pub grid: bool,
    pub scene_camera: bool,
    pub through_camera: bool,
    pub hints: bool,
    pub orbit_speed: f32,
    pub invert_vertical: bool,
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub target: Vec3,
}
impl Default for Viewport {
    fn default() -> Self {
        Self {
            pick: Arc::new(AtomicUsize::new(0)),
            click_pick: Arc::new(AtomicUsize::new(usize::MAX)),
            click_ids: None,
            gesture: None,
            sequence: 0,
            tool: Tool::Select,
            grid: true,
            scene_camera: true,
            through_camera: false,
            hints: true,
            orbit_speed: 1.,
            invert_vertical: false,
            yaw: 0.36,
            pitch: -0.18,
            distance: 6.9,
            target: Vec3::new(0., 0.8, 1.35),
        }
    }
}
fn scene_camera(
    ui: &egui::Ui,
    p: &Project,
    rect: Rect,
    pv: Mat4,
    selected: Option<&str>,
) -> Option<(String, Rect)> {
    let camera = p.scene.objects.iter().find(|o| o.kind == "camera")?;
    let (world, visible) = p.scene.world(camera);
    if !visible {
        return None;
    }
    let active = selected == Some(&camera.id);
    let color = if active {
        Color32::from_rgb(188, 219, 255)
    } else {
        Color32::from_rgb(138, 162, 183)
    };
    let painter = ui.painter().with_clip_rect(rect);
    let center = world.w_axis.truncate();
    let facing = world.transform_vector3(Vec3::NEG_Z);
    let z = camera
        .number("far", 100.)
        .min(4.5)
        .max(camera.number("near", 0.05) + 0.01);
    let y =
        (camera.number("fov", 30.).to_radians() / 2.).tan() * z * camera.number("frameHeight", 1.);
    let window_aspect = (p.config["window"]["width"].as_f64().unwrap_or(520.)
        / p.config["window"]["height"]
            .as_f64()
            .unwrap_or(720.)
            .max(1.)) as f32;
    let x = y * window_aspect * camera.number("frameWidth", 1.) / camera.number("frameHeight", 1.);
    let corners = [
        Vec3::new(-x, -y, -z),
        Vec3::new(x, -y, -z),
        Vec3::new(x, y, -z),
        Vec3::new(-x, y, -z),
    ]
    .map(|v| world.transform_point3(v));
    for (i, &corner) in corners.iter().enumerate() {
        for (start, end) in [(center, corner), (corner, corners[(i + 1) % 4])] {
            if let Some(line) = project_edge(pv, rect, start, end) {
                painter.line_segment(
                    line,
                    Stroke::new(
                        if active { 1.25_f32 } else { 0.75_f32 },
                        color.gamma_multiply(if active { 0.72 } else { 0.34 }),
                    ),
                );
            }
        }
    }
    let safe = rect.shrink(27.);
    let at = project_point(pv, rect, center)
        .unwrap_or_else(|| {
            let toward = project_point(pv, rect, center + facing * 6.).unwrap_or(rect.center());
            Pos2::new(
                if toward.x > rect.center().x {
                    safe.right()
                } else {
                    safe.left()
                },
                toward.y,
            )
        })
        .clamp(safe.min, safe.max);
    let body = Rect::from_center_size(at, Vec2::new(28., 18.));
    painter.rect_filled(body, 3., Color32::from_gray(38));
    painter.rect_stroke(
        body.shrink2(Vec2::new(5., 4.)),
        1.,
        Stroke::new(1.3_f32, color),
        egui::StrokeKind::Inside,
    );
    painter.circle_stroke(at, 2.4, Stroke::new(1.1_f32, color));
    if active {
        painter.text(
            at + Vec2::new(0., 13.),
            egui::Align2::CENTER_TOP,
            &camera.name,
            egui::FontId::proportional(11.),
            color,
        );
    }
    Some((camera.id.clone(), body.expand(3.)))
}
fn project_edge(pv: Mat4, rect: Rect, mut a: Vec3, mut b: Vec3) -> Option<[Pos2; 2]> {
    let p = pv * a.extend(1.);
    let q = pv * b.extend(1.);
    let da = p.z + p.w;
    let db = q.z + q.w;
    if da < 0. && db < 0. {
        return None;
    }
    if da < 0. {
        a = a.lerp(b, da / (da - db));
    }
    if db < 0. {
        b = b.lerp(a, db / (db - da));
    }
    Some([project_point(pv, rect, a)?, project_point(pv, rect, b)?])
}
fn project_point(matrix: Mat4, rect: Rect, point: Vec3) -> Option<Pos2> {
    let v = matrix * point.extend(1.);
    (v.is_finite() && v.w > 0.001).then(|| {
        rect.center()
            + Vec2::new(
                v.x / v.w * rect.width() * 0.5,
                -v.y / v.w * rect.height() * 0.5,
            )
    })
}

/// Match the rendered model, excluding the VRM 0 import-axis correction.
/// With motion baked into the pose, follow the horizontal pelvis displacement.
pub fn displayed_world(p: &Project, o: &Object, draws: &[Draw]) -> Mat4 {
    let Some(draw) = draws.iter().find(|d| d.id == o.id) else {
        return p.scene.world_preview(p.display_object(o), p.light_preview.as_ref()).0;
    };
    let rig = &draw.avatar.rig;
    let axes = if rig.vrm0 { Mat4::from_rotation_y(-std::f32::consts::PI) } else { Mat4::IDENTITY };
    if o.fields.get("applyRootMotion") != Some(&Value::Bool(true))
        && let Some(&hip) = rig.human.get("hips")
    {
        let rest = rig.rest[hip];
        let pose = draw.pose[hip];
        let forward = (pose * rest.inverse()).transform_vector3(Vec3::Z);
        let offset = (pose.w_axis - rest.w_axis).truncate().with_y(0.);
        return draw.model * Mat4::from_translation(offset)
            * Mat4::from_rotation_y(forward.x.atan2(forward.z)) * axes;
    }
    draw.model * axes
}

struct Handles {
    base: Pos2,
    directions: [Vec2; 3],
    count: usize,
}
impl Handles {
    fn new(world: Mat4, o: &Object, pv: Mat4, rect: Rect, tool: Tool) -> Option<Self> {
        let world = world.w_axis.truncate();
        let base = project_point(pv, rect, world)?;
        let mut directions = AXES.map(|axis| {
            project_point(pv, rect, world + axis * 0.15).map_or(Vec2::ZERO, |p| p - base)
        });
        // A camera-aligned axis still needs a visible handle.
        for (i, d) in directions.iter_mut().enumerate() {
            *d = if d.length() < 0.8 {
                [Vec2::X, -Vec2::Y, Vec2::new(-0.7, 0.7)][i]
            } else {
                d.normalized()
            };
        }
        let count = if tool == Tool::Scale && o.kind == "camera" {
            2
        } else {
            3
        };
        if !rect.expand(72.).contains(base) {
            return None;
        }
        Some(Self {
            base,
            directions,
            count,
        })
    }
    fn hit(&self, pos: Pos2) -> Option<usize> {
        self.directions[..self.count]
            .iter()
            .enumerate()
            .filter_map(|(i, d)| {
                let along = ((pos - self.base).dot(*d)).clamp(14., 65.);
                let distance = (pos - (self.base + along * *d)).length();
                (distance <= 13.).then_some((i, distance))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }
    fn paint(&self, ui: &egui::Ui, tool: Tool, active: Option<usize>) {
        let painter = ui.painter();
        painter.circle_filled(self.base, 4., Color32::from_rgb(222, 232, 248));
        for (i, (&direction, &color)) in self
            .directions
            .iter()
            .zip(COLORS.iter())
            .take(self.count)
            .enumerate()
        {
            let at = self.base + direction * 57.;
            let color = if active == Some(i) {
                Color32::WHITE
            } else {
                color
            };
            painter.line_segment(
                [self.base, at],
                Stroke::new(4.5_f32, Color32::from_rgb(19, 23, 33)),
            );
            if tool == Tool::Move {
                painter.arrow(self.base, direction * 56., Stroke::new(2_f32, color));
            } else {
                painter.line_segment([self.base, at], Stroke::new(2_f32, color));
            }
            match tool {
                Tool::Scale => {
                    painter.rect_filled(Rect::from_center_size(at, Vec2::splat(11.)), 2., color);
                }
                Tool::Rotate => {
                    painter.circle_filled(at, 7., Color32::from_rgb(23, 28, 40));
                    painter.circle_stroke(at, 6., Stroke::new(2_f32, color));
                }
                _ => {}
            }
            painter.text(
                at + direction * 15.,
                egui::Align2::CENTER_CENTER,
                ["X", "Y", "Z"][i],
                egui::FontId::monospace(11.),
                color,
            );
        }
    }
}
impl Gesture {
    fn operation(&self, at: Pos2) -> Value {
        let delta = at - self.origin;
        let amount = delta.dot(self.direction);
        let axis = self.axis.map(|i| AXES[i]);
        let o = &self.object;
        let patch = match self.tool {
            Tool::Move => {
                let world = axis.map_or_else(
                    || self.camera_rot * Vec3::new(delta.x, -delta.y, 0.),
                    |a| a * amount,
                ) * self.units;
                json!({"position":Vec3::from(o.position)+self.parent_inverse.transform_vector3(world)})
            }
            Tool::Rotate => {
                let rotation = axis.map_or(Vec3::new(-delta.y, delta.x, 0.) * 0.65, |a| {
                    a * amount * 0.65
                });
                if let Some(model) = self.model_transform {
                    let mut patch = json!({});
                    model.edit(o, "rotation", (Vec3::from(model.rotation) + rotation).into(), &mut patch);
                    patch
                } else {
                    json!({"rotation":Vec3::from(o.rotation)+rotation})
                }
            }
            Tool::Scale => {
                let factor = ((if axis.is_some() {
                    amount
                } else {
                    (delta.x - delta.y) * 0.707
                }) * 0.012)
                    .clamp(-5., 5.)
                    .exp();
                if o.kind == "camera" {
                    let mut patch = json!({});
                    for (i, key) in ["frameWidth", "frameHeight"].into_iter().enumerate() {
                        if self.axis.is_none_or(|selected| selected == i) {
                            patch[key] = json!((o.number(key, 1.) * factor).clamp(0.05, 20.));
                        }
                    }
                    patch
                } else {
                    let mut scale = o.scale;
                    for (i, value) in scale.iter_mut().enumerate() {
                        if self.axis.is_none_or(|selected| selected == i) {
                            *value *= factor;
                        }
                    }
                    if let Some(model) = self.model_transform {
                        let mut patch = json!({});
                        model.edit(o, "scale", scale, &mut patch);
                        patch
                    } else {
                        json!({"scale":scale})
                    }
                }
            }
            Tool::Select => unreachable!(),
        };
        json!({"op":"update","id":self.id,"patch":patch,"historyGroup":self.group})
    }
}
pub struct ViewportInput<'a> {
    pub project: &'a Project,
    pub renderer: Arc<Mutex<Renderer>>,
    pub draws: &'a [Draw],
    pub effect: Option<Value>,
    pub selected: Option<&'a str>,
    pub clean: bool,
    pub move_shortcut: bool,
    pub external_drop: Option<Pos2>,
}

pub struct SceneDrop {
    pub file: Option<Arc<FileDrag>>,
    pub position: Vec3,
    pub target: Option<String>,
}

fn drop_position(pv: Mat4, rect: Rect, at: Pos2, distance: f32) -> Vec3 {
    let inverse = pv.inverse();
    let ndc = Vec3::new(
        2. * (at.x - rect.left()) / rect.width() - 1.,
        1. - 2. * (at.y - rect.top()) / rect.height(),
        -1.,
    );
    let start = inverse.project_point3(ndc);
    let end = inverse.project_point3(ndc.with_z(1.));
    let direction = (end - start).normalize_or_zero();
    let floor = -start.y / direction.y;
    let depth = if (0. ..=distance * 4.).contains(&floor) { floor } else { distance };
    let point = (start + direction * depth).with_y(0.);
    if point.is_finite() { point } else { Vec3::ZERO }
}
impl Viewport {
    pub fn end_gesture(&mut self) {
        self.gesture = None;
    }

    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        input: ViewportInput<'_>,
    ) -> (Option<Option<String>>, Option<Value>, Option<SceneDrop>) {
        let ViewportInput {
            project,
            renderer,
            draws,
            effect,
            selected,
            clean,
            move_shortcut,
            external_drop,
        } = input;
        let rect = ui.available_rect_before_wrap();
        let response = ui.allocate_rect(rect, Sense::click_and_drag());
        let ([position, origin], delta, scroll, pressed, down, shift) = ui.input(|i| {
            (
                [i.pointer.interact_pos(), i.pointer.press_origin()],
                i.pointer.delta(),
                i.smooth_scroll_delta.y,
                i.pointer.primary_pressed(),
                i.pointer.primary_down() && i.viewport().focused != Some(false),
                i.modifiers.shift,
            )
        });
        if response.hovered() && !self.through_camera {
            self.distance = (self.distance * (-scroll * 0.003).exp()).clamp(0.2, 100.);
        }
        let navigate = response.hovered()
            && !self.through_camera
            && (!ui.ctx().wants_keyboard_input() || response.has_focus())
            && ui.input(|i| {
                i.viewport().focused != Some(false)
                    && !i.modifiers.ctrl
                    && !i.modifiers.alt
                    && !i.modifiers.command
            });
        if move_shortcut && !navigate {
            self.tool = Tool::Move;
        }
        let rotation = Quat::from_rotation_y(self.yaw) * Quat::from_rotation_x(self.pitch);
        let units = (self.distance * 0.8284) / rect.height().max(1.);
        if navigate && self.gesture.is_none() {
            let (movement, elapsed) = ui.input(|i| {
                let held = |key| u8::from(i.key_down(key)) as f32;
                let movement = Vec3::new(held(Key::D) - held(Key::A), 0., held(Key::S) - held(Key::W));
                (movement, i.stable_dt.min(0.05))
            });
            if movement != Vec3::ZERO {
                self.target += rotation * movement.normalize() * (4. * elapsed);
                ui.ctx().request_repaint();
            }
        }
        if response.dragged_by(PointerButton::Secondary)
            || response.dragged_by(PointerButton::Middle)
        {
            self.target += rotation * Vec3::new(-delta.x, delta.y, 0.) * units;
        }
        let pv = if self.through_camera {
            crate::runtime::lens(project, (rect.width() / rect.height().max(1.)).max(0.01))
        } else {
            Mat4::perspective_rh_gl(
                45f32.to_radians(),
                (rect.width() / rect.height().max(1.)).max(0.01),
                0.015,
                350.,
            ) * Mat4::look_at_rh(
                self.target + rotation * Vec3::Z * self.distance,
                self.target,
                Vec3::Y,
            )
        };
        let object = selected.and_then(|id| project.scene.get(id).ok());
        let picked = self
            .pick
            .load(Ordering::Relaxed)
            .checked_sub(1)
            .and_then(|i| draws.get(i));
        let handles = object
            .filter(|o| self.tool != Tool::Select && !clean && project.scene.world(o).1)
            .and_then(|o| Handles::new(displayed_world(project, o, draws), o, pv, rect, self.tool));
        let axis = position.and_then(|pos| handles.as_ref()?.hit(pos));
        let next = self.click_pick.swap(usize::MAX, Ordering::Relaxed);
        let mut select = if next == usize::MAX {
            None
        } else {
            self.click_ids.take().map(|ids| {
                next.checked_sub(1)
                    .and_then(|index| ids.get(index).cloned())
                    .filter(|id| project.scene.get(id).is_ok())
            })
        };
        let mut op = None;
        if pressed
            && !shift
            && (response.hovered()
                || position
                    .is_some_and(|p| rect.contains(p) && response.is_pointer_button_down_on()))
            && let Some(start) = origin.or(position)
        {
            if let Some(draw) = picked.filter(|_| self.tool != Tool::Select && axis.is_none()) {
                select = Some(Some(draw.id.clone()));
            }
            if self.tool != Tool::Select {
                let target = if axis.is_some() {
                    object
                } else {
                    picked.and_then(|d| project.scene.get(&d.id).ok())
                };
                if let Some(o) = target {
                    self.sequence = self.sequence.wrapping_add(1);
                    let parent_inverse = o
                        .parent
                        .as_deref()
                        .and_then(|id| project.scene.get(id).ok())
                        .map_or(Mat4::IDENTITY, |parent| {
                            project.scene.world(parent).0.inverse()
                        });
                    self.gesture = Some(Gesture {
                        id: o.id.clone(),
                        tool: self.tool,
                        axis,
                        direction: axis
                            .and_then(|i| handles.as_ref().map(|h| h.directions[i]))
                            .unwrap_or(Vec2::X),
                        origin: start,
                        object: o.clone(),
                        model_transform: ModelTransform::current(project, o, draws),
                        units,
                        parent_inverse,
                        camera_rot: rotation,
                        last_position: None,
                        group: self.sequence,
                    });
                }
            }
        }
        if let Some(gesture) = &mut self.gesture {
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            if let Some(at) = position.filter(|at| {
                (gesture.last_position.is_some() || at.distance(gesture.origin) > 2.)
                    && Some(*at) != gesture.last_position
            }) {
                gesture.last_position = Some(at);
                op = Some(gesture.operation(at));
            }
        } else if response.dragged_by(egui::PointerButton::Primary) && !self.through_camera {
            let speed = 0.008 * self.orbit_speed;
            self.yaw -= delta.x * speed;
            let direction = if self.invert_vertical { -1. } else { 1. };
            self.pitch = (self.pitch - direction * delta.y * speed).clamp(-1.5, 1.5);
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        } else if axis.is_some() {
            ui.ctx().set_cursor_icon(if self.tool == Tool::Rotate {
                CursorIcon::Crosshair
            } else {
                CursorIcon::Grab
            });
        }
        let dragging = self.gesture.as_ref().is_some_and(|g| g.last_position.is_some());
        if !down {
            self.end_gesture();
        }
        let click = response.clicked() && axis.is_none() && !dragging;
        let pointer = ui
            .input(|i| i.pointer.hover_pos())
            .filter(|p| rect.contains(*p) && !dragging)
            .map(|p| {
                let scale = ui.ctx().pixels_per_point();
                (
                    (p.x * scale) as i32,
                    ((ui.ctx().screen_rect().bottom() - p.y) * scale) as i32 - 1,
                )
            });
        if click && pointer.is_some() {
            self.click_ids = Some(draws.iter().map(|draw| draw.id.clone()).collect());
            ui.ctx().request_repaint();
        }
        render::draw(
            ui,
            rect,
            renderer,
            pv,
            draws.to_vec(),
            effect,
            render::ViewOptions {
                present: true,
                vhs: crate::plugins::vhs(project),
                view: render::View::Scene,
                lights: project.lights(),
                grid: self.grid && !clean,
                pick: pointer.map(|pixel| render::Pick {
                    pixel,
                    immediate: click,
                    result: if click {
                        self.click_pick.clone()
                    } else {
                        self.pick.clone()
                    },
                }),
                selected: selected.and_then(|id| draws.iter().position(|draw| draw.id == id)),
            },
        );
        if !clean
            && self.scene_camera
            && !self.through_camera
            && let Some((id, marker)) = scene_camera(ui, project, rect, pv, selected)
            && response.clicked()
            && position.is_some_and(|p| marker.contains(p))
        {
            select = Some(Some(id));
            self.click_ids = None;
        }
        if !clean && !self.through_camera {
            let painter = ui.painter().with_clip_rect(rect);
            let mut nearest = 12.;
            for light in project.scene.objects.iter().filter(|o| o.kind == "light") {
                let light = project.display_object(light);
                let (world, visible) = project.scene.world_preview(light, project.light_preview.as_ref());
                if !visible {
                    continue;
                }
                let center = world.w_axis.truncate();
                let active = selected == Some(light.id.as_str());
                let stroke = Stroke::new(
                    if active { 2. } else { 1_f32 },
                    Color32::from_rgb(251, 211, 121),
                );
                let outline = Stroke::new(
                    if active { 1.5 } else { 1_f32 },
                    stroke.color.gamma_multiply(if active { 0.9 } else { 0.4 }),
                );
                let ring = |base: Vec3, x: Vec3, y: Vec3, spokes: bool| {
                    const SEGMENTS: usize = 64;
                    let mut previous = base + x;
                    for i in 1..=SEGMENTS {
                        let angle = i as f32 * std::f32::consts::TAU / SEGMENTS as f32;
                        let (sin, cos) = angle.sin_cos();
                        let point = base + x * cos + y * sin;
                        if let Some(line) = project_edge(pv, rect, previous, point) {
                            painter.line_segment(line, outline);
                        }
                        if spokes && i % (SEGMENTS / 4) == 0
                            && let Some(line) = project_edge(pv, rect, center, point)
                        {
                            painter.line_segment(line, outline);
                        }
                        previous = point;
                    }
                };
                if light.is_point_light() {
                    let radius = light.number("range", crate::project::DEFAULT_LIGHT_RANGE);
                    let [x, y, z] = [Vec3::X, Vec3::Y, Vec3::Z].map(|axis| axis * radius);
                    ring(center, x, y, false);
                    ring(center, y, z, false);
                    ring(center, z, x, false);
                } else if let Some(cone) = light.light_cone(world) {
                    let base = center - cone.basis.z_axis * cone.range;
                    let [x, y] = cone.radii();
                    ring(base, x, y, true);
                }
                let Some(at) = project_point(pv, rect, center).filter(|at| rect.contains(*at)) else {
                    continue;
                };
                painter.circle_stroke(at, 5., stroke);
                for d in [Vec2::X, -Vec2::X, Vec2::Y, -Vec2::Y] {
                    painter.line_segment([at + d * 7., at + d * 10.], stroke);
                }
                if click
                    && let Some(distance) = position
                        .map(|pos| pos.distance(at))
                        .filter(|d| *d < nearest)
                {
                    select = Some(Some(light.id.clone()));
                    nearest = distance;
                    self.click_ids = None;
                }
            }
        }
        if !clean
            && let Some(o) = object.filter(|o| o.kind == "group")
            && let Some(at) = project_point(pv, rect, project.scene.world(o).0.w_axis.truncate())
        {
            ui.painter()
                .circle_stroke(at, 7., Stroke::new(1f32, Color32::from_gray(193)));
        }
        if let Some(handles) = handles {
            handles.paint(
                ui,
                self.tool,
                self.gesture.as_ref().and_then(|g| g.axis).or(axis),
            );
        }
        let file = response.dnd_release_payload::<FileDrag>();
        let drop = external_drop.filter(|at| rect.contains(*at))
            .or_else(|| position.filter(|at| file.is_some() && rect.contains(*at)))
            .map(|at| {
                let target = picked.map(|draw| draw.id.as_str()).into_iter().chain(selected)
                    .find(|id| project.scene.get(id).is_ok_and(|o| o.kind == "model"
                        && o.file.as_deref().is_some_and(|path| !crate::avatar::is_obj(path))));
                SceneDrop {
                    file,
                    position: drop_position(pv, rect, at, self.distance),
                    target: target.map(str::to_owned),
                }
            });
        if response.dnd_hover_payload::<FileDrag>().is_some() {
            ui.painter().rect_stroke(rect, 0., Stroke::new(1_f32, crate::editor::ACCENT), egui::StrokeKind::Inside);
        }
        if !clean && self.hints {
            let painter = ui.painter();
            let label = match self.tool {
                Tool::Select => "ЛКМ · выбор и орбита",
                Tool::Move => "Перетяните модель или ось",
                Tool::Rotate => "Перетяните модель или маркер оси",
                Tool::Scale => "Перетяните модель или маркер оси",
            };
            let font = egui::FontId::proportional(12.);
            let fg = Color32::from_rgb(176, 189, 211);
            let galley = painter.layout_no_wrap(
                format!("{label}   ·   WASD движение   ·   ПКМ сдвиг   ·   Колесо зум"),
                font,
                fg,
            );
            let at = rect.left_bottom() + Vec2::new(14., -12. - galley.size().y);
            painter.rect_filled(
                Rect::from_min_size(at, galley.size()).expand2(Vec2::new(7., 4.)),
                6.,
                Color32::from_rgb(18, 24, 34),
            );
            painter.galley(at, galley, fg);
        }
        (select, op, drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn displayed_model_follows_root_and_baked_movement() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("assets")).unwrap();
        let p = Project::open(dir.path().to_owned()).unwrap();
        let mut object: Object = serde_json::from_value(json!({
            "id":"m","name":"m","type":"model","applyRootMotion":true
        })).unwrap();
        let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/models/inka.vrm");
        let avatar = crate::avatar::load(&file).unwrap();
        let axes = if avatar.rig.vrm0 { Mat4::from_rotation_y(std::f32::consts::PI) } else { Mat4::IDENTITY };
        let world = Mat4::from_rotation_translation(Quat::from_rotation_y(0.7), Vec3::X);
        let mut pose = avatar.rig.rest.clone();
        let hip = avatar.rig.human["hips"];
        let turn = Mat4::from_rotation_y(0.3);
        let origin = pose[hip].w_axis;
        pose[hip] = turn * pose[hip];
        pose[hip].w_axis = origin + Vec3::Z.extend(0.);
        let draws = [Draw {
            id: object.id.clone(), avatar, pose: Arc::new(pose), model: world * axes,
            tint: [1.; 4], expressions: Default::default(), arm_occlusion: None,
        }];
        assert!(displayed_world(&p, &object, &draws).abs_diff_eq(world, 1e-5));
        object.fields.insert("applyRootMotion".into(), json!(false));
        let expected = world * axes * Mat4::from_translation(Vec3::Z) * turn * axes.inverse();
        assert!(displayed_world(&p, &object, &draws).abs_diff_eq(expected, 1e-5));
    }

    #[test]
    fn live_transform_edits_preserve_the_animated_pivot() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("assets")).unwrap();
        let mut p = Project::open(dir.path().to_owned()).unwrap();
        let group = p.edit(&json!({"op":"add","object":{"type":"group",
            "position":[1,2,3],"rotation":[0,30,0],"scale":[2,2,2]}})).unwrap();
        let id = p.edit(&json!({"op":"add","object":{"type":"model","parent":group,
            "file":"avatar.vrm","applyRootMotion":true,"scale":[1,2,3]}})).unwrap();
        let id = id.as_str().unwrap();
        p.scene.root_motion.insert(id.into(), crate::root_motion::Delta {
            p: Vec3::new(0.5, 0., 1.), q: Quat::from_rotation_y(90f32.to_radians()),
        });
        let current = |p: &Project| ModelTransform::current(p, p.scene.get(id).unwrap(), &[]).unwrap();
        assert!((current(&p).rotation[1] - 120.).abs() < 0.001);
        for (key, values) in [
            ("position", [5., 4., -1.]),
            ("rotation", [0., -145., 0.]),
            ("scale", [0.5, 1., 2.]),
        ] {
            let mut patch = json!({});
            current(&p).edit(p.scene.get(id).unwrap(), key, values, &mut patch);
            p.edit(&json!({"op":"update","id":id,"patch":patch})).unwrap();
            assert!(Vec3::from(current(&p).position).distance(Vec3::new(5., 4., -1.)) < 1e-4);
        }
        assert!((current(&p).rotation[1] + 145.).abs() < 0.001);
        assert_eq!(p.scene.get(id).unwrap().scale, [0.5, 1., 2.]);
    }

    #[test]
    fn perspective_drop_projects_to_scene_floor() {
        let target = Vec3::new(1., 0., 2.);
        let pv = Mat4::perspective_rh_gl(0.9, 1., 0.1, 100.)
            * Mat4::look_at_rh(Vec3::new(0., 4., 6.), target, Vec3::Y);
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::splat(500.));
        assert!(drop_position(pv, rect, rect.center(), 6.).distance(target) < 0.0001);
    }

    #[test]
    fn move_uses_screen_up_as_world_up() {
        let object =
            serde_json::from_value(json!({"id":"model","name":"Model","type":"model"})).unwrap();
        let g = Gesture {
            id: "model".into(),
            tool: Tool::Move,
            axis: None,
            direction: Vec2::X,
            origin: Pos2::ZERO,
            object,
            model_transform: None,
            group: 1,
            units: 0.1,
            parent_inverse: Mat4::IDENTITY,
            camera_rot: Quat::IDENTITY,
            last_position: None,
        };
        assert_eq!(
            g.operation(Pos2::new(0., -10.))["patch"]["position"],
            json!([0., 1., 0.])
        );
    }
}
