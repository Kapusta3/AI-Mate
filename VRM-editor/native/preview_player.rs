use crate::{
    animation::Clip,
    avatar::Avatar,
    render::{self, Draw, Renderer},
    secondary::{self, SpringState},
};
use eframe::egui::{self, Align2, Color32, FontId, Rect, Sense, Stroke, Ui, Vec2, pos2, vec2};
use glam::{Mat4, Quat, Vec3};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

pub struct Model {
    avatar: Arc<Avatar>,
    pub clip: Option<Clip>,
    transform: Mat4,
    bounds: (Vec3, Vec3),
}

impl Model {
    // Measured once on the loader thread. Framing must not depend on the
    // current frame, even when the actor bends down or reaches sideways.
    pub fn new(avatar: Arc<Avatar>, clip: Option<Clip>) -> Self {
        let rig = &avatar.rig;
        let transform = if rig.vrm0 {
            Mat4::from_rotation_y(std::f32::consts::PI)
        } else {
            Mat4::IDENTITY
        };
        let bounds = avatar.static_bounds.unwrap_or_else(|| {
            let mut min = Vec3::splat(f32::INFINITY);
            let mut max = -min;
            let mut pose = rig.base.clone();
            let samples = clip
                .as_ref()
                .map_or(1, |c| (c.duration * c.rate).ceil().clamp(1., 160.) as usize);
            let height = rig
                .human
                .get("head")
                .map_or(1.6, |&i| rig.rest[i].w_axis.y.abs())
                .max(0.1);
            for k in 0..=samples {
                if let Some(c) = &clip {
                    c.sample(c.duration * k as f32 / samples as f32, &mut pose);
                } else {
                    relax_arms(&avatar, &mut pose);
                }
                let world = rig.worlds(&pose);
                for (bone, &i) in &rig.human {
                    let p = transform.transform_point3(world[i].w_axis.truncate());
                    let pad = match bone.as_str() {
                        "head" => Vec3::new(0.14, 0.225, 0.14),
                        "leftFoot" | "rightFoot" => Vec3::new(0.06, 0.07, 0.1),
                        _ => Vec3::splat(0.045),
                    } * height;
                    min = min.min(p - pad);
                    max = max.max(p + pad);
                }
            }
            if min.is_finite() && max.is_finite() {
                (min, max)
            } else {
                (Vec3::new(-0.5, 0., -0.5), Vec3::new(0.5, 2., 0.5))
            }
        });
        Self {
            avatar,
            clip,
            transform,
            bounds,
        }
    }
}

fn relax_arms(avatar: &Avatar, pose: &mut [crate::avatar::Transform]) {
    for (key, z) in [("leftUpperArm", -1.2), ("rightUpperArm", 1.2)] {
        if let Some(&node) = avatar.rig.human.get(key) {
            pose[node].q = avatar
                .rig
                .normalized_rotation(node, Quat::from_rotation_z(z));
        }
    }
}

struct Camera {
    yaw: f32,
    pitch: f32,
    zoom: f32,
    pan: Vec2,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            yaw: 0.,
            pitch: 0.105,
            zoom: 1.,
            pan: Vec2::ZERO,
        }
    }
}

impl Camera {
    fn projection(&self, (min, max): (Vec3, Vec3), size: Vec2) -> Mat4 {
        let center = (max + min) * 0.5;
        let half = ((max - min) * 0.5).max(Vec3::splat(0.001));
        let rotation = Quat::from_rotation_y(self.yaw) * Quat::from_rotation_x(-self.pitch);
        let right = rotation * Vec3::X;
        let up = rotation * Vec3::Y;
        let aspect = size.x / size.y;
        let height = half.dot(up.abs()).max(half.dot(right.abs()) / aspect) * 1.065 / self.zoom;
        let width = height * aspect;
        let center = center + (up * self.pan.y - right * self.pan.x) * (2. * height);
        let distance = half.length() * 4.;
        let eye = center + rotation * Vec3::Z * distance;
        Mat4::orthographic_rh_gl(-width, width, -height, height, 0.001, distance * 2.)
            * Mat4::look_at_rh(eye, center, up)
    }

    fn interact(&mut self, ui: &mut Ui, rect: Rect) {
        let response = ui
            .allocate_rect(rect, Sense::click_and_drag())
            .on_hover_and_drag_cursor(egui::CursorIcon::Grab);
        if response.double_clicked() {
            *self = Self::default();
        } else if response.dragged_by(egui::PointerButton::Primary) {
            self.yaw -= response.drag_delta().x * 0.012;
            self.pitch = (self.pitch + response.drag_delta().y * 0.009).clamp(-1.35, 1.35);
        } else if response.dragged_by(egui::PointerButton::Secondary)
            || response.dragged_by(egui::PointerButton::Middle)
        {
            self.pan += response.drag_delta() / rect.height();
        }
        if let Some(pointer) = response.hover_pos() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0. {
                let zoom = (self.zoom * (scroll * 0.004).exp()).clamp(0.35, 8.);
                let anchor = (pointer - rect.center()) / rect.height();
                self.pan = anchor + (self.pan - anchor) * (zoom / self.zoom);
                self.zoom = zoom;
            }
        }
    }
}

pub struct Player {
    expanded: bool,
    playing: bool,
    time: f32,
    speed: f32,
    last_tick: Option<f64>,
    camera: Camera,
    springs: SpringState,
    cached: Option<(f32, Arc<Vec<Mat4>>)>,
}

impl Default for Player {
    fn default() -> Self {
        Self {
            expanded: false,
            playing: true,
            time: 0.,
            speed: 1.,
            last_tick: None,
            camera: Camera::default(),
            springs: SpringState::default(),
            cached: None,
        }
    }
}

#[derive(Clone, Copy)]
enum Icon {
    Play,
    Pause,
    Back,
    Forward,
    Expand,
    Reset,
}

fn button(ui: &mut Ui, icon: Icon, hint: &str) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(22., 21.), Sense::click());
    let painter = ui.painter();
    if response.hovered() {
        painter.rect_filled(rect, 3., Color32::from_gray(66));
    }
    let c = rect.center();
    let ink = Color32::from_gray(226);
    let line = Stroke::new(1.5_f32, ink);
    match icon {
        Icon::Play | Icon::Back | Icon::Forward => {
            let dir = if matches!(icon, Icon::Back) { -1. } else { 1. };
            let play = matches!(icon, Icon::Play);
            let r = if play { 5.5 } else { 4. };
            let x = dir * r;
            painter.add(egui::Shape::convex_polygon(
                vec![c + vec2(-x, -r), c + vec2(x, 0.), c + vec2(-x, r)],
                if play {
                    Color32::from_rgb(147, 204, 248)
                } else {
                    ink
                },
                Stroke::NONE,
            ));
            if !play {
                painter.vline(c.x + dir * 5., c.y - 5. ..=c.y + 5., line);
            }
        }
        Icon::Pause => {
            for dx in [-3., 3.] {
                painter.rect_filled(
                    Rect::from_center_size(c + vec2(dx, 0.), vec2(3., 11.)),
                    0.5,
                    Color32::from_rgb(147, 204, 248),
                );
            }
        }
        Icon::Expand | Icon::Reset => {
            for x in [-1., 1.] {
                for y in [-1., 1.] {
                    let p = c + vec2(x, y) * 6.;
                    painter.line_segment([p, p - vec2(x * 4., 0.)], line);
                    painter.line_segment([p, p - vec2(0., y * 4.)], line);
                }
            }
            if matches!(icon, Icon::Reset) {
                painter.circle_stroke(c, 2.4, line);
            }
        }
    }
    response.on_hover_text(hint).clicked()
}

fn clock(seconds: f32) -> String {
    let t = (seconds * 10.).round() as u32;
    format!("{}:{:02}.{}", t / 600, t / 10 % 60, t % 10)
}

impl Player {
    pub fn select(&mut self, animation: bool) {
        let expanded = self.expanded && animation;
        *self = Self {
            expanded,
            speed: self.speed,
            ..Self::default()
        };
    }

    pub fn invalidate_pose(&mut self) {
        self.last_tick = None;
        self.springs.clear();
        self.cached = None;
    }

    pub fn show(&mut self, ui: &mut Ui, model: &Model, name: &str, renderer: Arc<Mutex<Renderer>>) {
        if self.expanded {
            ui.add(egui::Label::new(name).truncate());
            if ui.button("Свернуть просмотр").clicked() {
                self.expanded = false;
            }
            let mut open = true;
            egui::Window::new(name)
                .id(egui::Id::new("animation_window"))
                .open(&mut open)
                .collapsible(false)
                .min_size(vec2(320., 310.))
                .default_size(vec2(540., 550.))
                .default_pos(ui.ctx().screen_rect().center() - vec2(270., 290.))
                .show(ui.ctx(), |ui| {
                    let rect = ui.available_rect_before_wrap();
                    self.player(ui, rect, model, renderer, true);
                });
            if !open || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.expanded = false;
            }
        } else {
            let area = ui.available_rect_before_wrap().intersect(ui.clip_rect());
            if area.height() < 45. || area.width() < 80. {
                return;
            }
            ui.spacing_mut().item_spacing = vec2(2., 2.);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if button(ui, Icon::Expand, "Развернуть просмотр") {
                        self.expanded = true;
                    }
                    if button(ui, Icon::Reset, "Сбросить камеру") {
                        self.camera = Camera::default();
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.add(egui::Label::new(name).truncate())
                            .on_hover_text(name);
                    });
                });
            });
            let rect = ui.available_rect_before_wrap().intersect(area);
            self.player(ui, rect, model, renderer, false);
        }
    }

    fn player(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        model: &Model,
        renderer: Arc<Mutex<Renderer>>,
        large: bool,
    ) {
        let mut stage = rect;
        if let Some(clip) = &model.clip {
            let controls = if rect.height() > 70. { 39. } else { 23. };
            stage.max.y -= controls;
            let mut bar = ui.new_child(egui::UiBuilder::new().id_salt("transport").max_rect(
                Rect::from_min_max(pos2(rect.left(), stage.bottom()), rect.max),
            ));
            bar.spacing_mut().item_spacing = vec2(2., 1.);
            self.transport(&mut bar, clip, controls > 30., large);
        } else if large {
            stage.max.y -= 27.;
            let mut bar = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(
                pos2(rect.left(), stage.bottom()),
                rect.max,
            )));
            if button(&mut bar, Icon::Reset, "Сбросить камеру") {
                self.camera = Camera::default();
            }
        }
        if stage.height() > 4. && stage.width() > 4. {
            self.camera.interact(ui, stage);
            let projection = self.camera.projection(model.bounds, stage.size());
            let pose = self.pose(model);
            let draw = Draw {
                id: "asset-preview".into(),
                avatar: model.avatar.clone(),
                pose,
                model: model.transform,
                tint: [1.; 4],
                arm_occlusion: None,
                expressions: Default::default(),
            };
            render::draw(
                ui,
                stage,
                renderer,
                projection,
                vec![draw],
                None,
                render::ViewOptions {
                    present: true,
                    vhs: None,
                    view: render::View::Preview,
                    lights: None,
                    grid: false,
                    pick: None,
                    selected: None,
                },
            );
        }
        ui.advance_cursor_after_rect(rect);
    }
    fn transport(&mut self, ui: &mut Ui, clip: &Clip, timeline: bool, large: bool) {
        let duration = clip.duration;
        self.time = self.time.clamp(0., duration);
        if timeline {
            let (rect, response) =
                ui.allocate_exact_size(vec2(ui.available_width(), 16.), Sense::click_and_drag());
            let track = rect.shrink2(vec2(5., 0.));
            if let Some(pos) = response.interact_pointer_pos()
                && (response.is_pointer_button_down_on()
                    || response.clicked()
                    || response.dragged())
            {
                self.time = ((pos.x - track.left()) / track.width()).clamp(0., 1.) * duration;
                self.playing = false;
                self.invalidate_pose();
            }
            let painter = ui.painter();
            let x = track.left() + self.time / duration * track.width();
            let y = track.center().y;
            let accent = Color32::from_rgb(130, 192, 239);
            painter.hline(
                track.x_range(),
                y,
                Stroke::new(3_f32, Color32::from_gray(77)),
            );
            painter.hline(track.left()..=x, y, Stroke::new(3_f32, accent));
            if let Some(pos) = response.hover_pos() {
                let t = ((pos.x - track.left()) / track.width()).clamp(0., 1.) * duration;
                painter.vline(pos.x, y - 4. ..=y + 4., Stroke::new(1_f32, Color32::WHITE));
                response.on_hover_text(clock(t));
            }
            painter.circle_filled(pos2(x, y), 4., accent);
        }
        let width = ui.available_width();
        ui.horizontal(|ui| {
            let steps = width >= 225.;
            if steps && button(ui, Icon::Back, "Предыдущий кадр") {
                self.step(clip, -1.);
            }
            let (icon, label) = if self.playing {
                (Icon::Pause, "Пауза")
            } else {
                (Icon::Play, "Воспроизвести")
            };
            if button(ui, icon, label) {
                self.playing = !self.playing;
                self.last_tick = None;
            }
            if steps && button(ui, Icon::Forward, "Следующий кадр") {
                self.step(clip, 1.);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if large && button(ui, Icon::Reset, "Сбросить камеру") {
                    self.camera = Camera::default();
                }
                egui::ComboBox::from_id_salt("speed")
                    .width(if width >= 225. { 62. } else { 51. })
                    .selected_text(format!("{}×", self.speed))
                    .show_ui(ui, |ui| {
                        for rate in [0.25, 0.5, 0.75, 1., 1.25, 1.5, 2.] {
                            ui.selectable_value(&mut self.speed, rate, format!("{rate}×"));
                        }
                    })
                    .response
                    .on_hover_text("Скорость воспроизведения");
                if large && ui.available_width() > 200. {
                    ui.label(
                        egui::RichText::new(format!("{:.0}%", self.camera.zoom * 100.)).small(),
                    )
                    .on_hover_text(
                        "Колесо — масштаб\nЛКМ — вращение\nПКМ — сдвиг\nДвойной клик — сброс",
                    );
                }
                let w = ui.available_width();
                if w > 38. {
                    let text = if w > 101. {
                        format!("{} / {}", clock(self.time), clock(duration))
                    } else {
                        clock(self.time)
                    };
                    let (r, _) = ui.allocate_exact_size(vec2(w, 21.), Sense::hover());
                    ui.painter().text(
                        r.center(),
                        Align2::CENTER_CENTER,
                        text,
                        FontId::monospace(11.),
                        Color32::from_gray(200),
                    );
                }
            });
        });
        if self.playing {
            let now = ui.input(|i| i.time);
            if let Some(previous) = self.last_tick.replace(now) {
                let elapsed = (now - previous).clamp(0., 0.1);
                self.time = (f64::from(self.time) + elapsed * f64::from(self.speed))
                    .rem_euclid(f64::from(duration)) as f32;
            }
            ui.ctx().request_repaint_after(Duration::from_millis(16));
        } else {
            self.last_tick = None;
        }
    }

    fn step(&mut self, clip: &Clip, direction: f32) {
        self.playing = false;
        self.time =
            (((self.time * clip.rate).round() + direction) / clip.rate).clamp(0., clip.duration);
        self.invalidate_pose();
    }

    fn pose(&mut self, model: &Model) -> Arc<Vec<Mat4>> {
        let mut dt = 0.;
        if let Some((last, worlds)) = &self.cached {
            if *last == self.time {
                return worlds.clone();
            }
            dt = self.time - last;
            if !(0. ..=0.1).contains(&dt) {
                self.springs.clear();
                dt = 0.;
            }
        }
        let avatar = &model.avatar;
        let mut pose = avatar.rig.base.clone();
        if let Some(clip) = &model.clip {
            clip.sample(self.time, &mut pose);
        } else {
            relax_arms(avatar, &mut pose);
        }
        let worlds = Arc::new(secondary::simulate(
            &avatar.rig,
            &avatar.springs,
            model.clip.as_ref(),
            &mut self.springs,
            &mut pose,
            dt,
        ));
        self.cached = Some((self.time, worlds.clone()));
        worlds
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn framing_fits_portrait_landscape_and_rotated_views() {
        let bounds = (Vec3::new(-0.7, -0.1, -0.4), Vec3::new(0.9, 1.9, 0.3));
        for yaw in [0., 1., 3.] {
            let camera = Camera {
                yaw,
                ..Default::default()
            };
            for size in [vec2(180., 125.), vec2(410., 630.), vec2(600., 90.)] {
                let pv = camera.projection(bounds, size);
                for i in 0..8 {
                    let p = Vec3::select(
                        glam::BVec3::new(i & 1 != 0, i & 2 != 0, i & 4 != 0),
                        bounds.0,
                        bounds.1,
                    );
                    assert!(pv.project_point3(p).abs().max_element() < 1.);
                }
            }
        }
    }

    #[test]
    fn stepping_pauses_and_clamps_at_both_ends() {
        let mut player = Player::default();
        let clip = Clip {
            duration: 1.,
            rate: 30.,
            body: vec![],
            preset: None,
            automatic: None,
            tracks: vec![],
            root: vec![],
        };
        player.step(&clip, -1.);
        assert!(!player.playing);
        assert_eq!(player.time, 0.);
        player.step(&clip, 1.);
        assert_eq!(player.time, 1. / 30.);
        player.time = 1.;
        player.step(&clip, 1.);
        assert_eq!(player.time, 1.);
        assert_eq!(clock(59.99), "1:00.0");
    }
}
