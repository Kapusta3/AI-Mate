use crate::{
    avatar::{is_model, is_obj},
    editor_project::{self, FileDrag, ProjectBrowser, ProjectLayout},
    project::{CONE_ANGLE_RANGE, DEFAULT_CONE_ANGLE, DEFAULT_LIGHT_RANGE, Project},
    render::{Antialiasing, Draw, Renderer},
    viewport::{Tool, Viewport, ViewportInput},
};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontFamily, FontId, Key, Margin, Pos2, Rect, RichText,
    Sense, Stroke, TextStyle, Vec2,
};
use glam::Vec3;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    path::Path,
    sync::{Arc, Mutex},
};
const HEADER: Color32 = Color32::from_gray(46);
const PANEL: Color32 = Color32::from_gray(37);
const CANVAS: Color32 = Color32::from_gray(35);
const BORDER: Color32 = Color32::from_gray(57);
const TEXT: Color32 = Color32::from_gray(227);
pub fn window_icon() -> Arc<egui::IconData> {
    static ICON: std::sync::OnceLock<Arc<egui::IconData>> = std::sync::OnceLock::new();
    ICON.get_or_init(|| {
        let image = image::load_from_memory(include_bytes!("../assets/tray.png"))
            .expect("AI Mate icon").into_rgba8();
        Arc::new(egui::IconData {
            width: image.width(),
            height: image.height(),
            rgba: image.into_raw(),
        })
    })
    .clone()
}
pub const MUTED: Color32 = Color32::from_gray(164);
pub const ACCENT: Color32 = Color32::from_rgb(61, 101, 142);
struct TreeRow {
    fold: egui::Response,
    visibility: egui::Response,
    name: egui::Response,
}
fn tree_row(
    ui: &mut egui::Ui,
    id: &str,
    depth: usize,
    label: &str,
    collapsed: Option<bool>,
    visible: Option<(bool, bool)>,
    kind: &str,
    selected: bool,
) -> TreeRow {
    let height = (ui.text_style_height(&TextStyle::Body) + 6.).max(20.);
    let (_, rect) = ui.allocate_space(Vec2::new(ui.available_width(), height));
    let eye = Rect::from_center_size(
        Pos2::new(rect.left() + 10., rect.center().y),
        Vec2::new(18., height),
    );
    let fold_at = (rect.left() + 22. + depth as f32 * 13.).min(rect.right() - 30.);
    let fold_rect = Rect::from_min_size(Pos2::new(fold_at, rect.top()), Vec2::new(16., height));
    let name_rect = Rect::from_min_max(Pos2::new(fold_rect.right(), rect.top()), rect.max);
    let fold = ui.interact(fold_rect, ui.id().with((id, "fold")), Sense::click());
    let visibility = ui.interact(
        eye,
        ui.id().with((id, "visible")),
        if visible.is_some() {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let name = ui.interact(
        name_rect,
        ui.id().with((id, "name")),
        Sense::click_and_drag(),
    );
    let painter = ui.painter();
    if selected {
        painter.rect_filled(rect, 1., ACCENT);
    } else if name.hovered() || fold.hovered() || visibility.hovered() {
        painter.rect_filled(rect, 0., Color32::from_gray(49));
    }
    if let Some((own, world)) = visible {
        let c = eye.center();
        let color = if own && world {
            MUTED
        } else {
            Color32::from_gray(96)
        };
        let stroke = Stroke::new(0.9_f32, color);
        painter.add(egui::Shape::closed_line(
            vec![
                c + Vec2::new(-5., 0.),
                c + Vec2::new(0., -3.),
                c + Vec2::new(5., 0.),
                c + Vec2::new(0., 3.),
            ],
            stroke,
        ));
        if own {
            painter.circle_filled(c, 1.3, color);
        } else {
            painter.line_segment([c + Vec2::new(-4., 4.), c + Vec2::new(4., -4.)], stroke);
        }
    }
    if let Some(closed) = collapsed {
        let v = if closed {
            [Vec2::new(-2., -3.), Vec2::new(2., 0.), Vec2::new(-2., 3.)]
        } else {
            [Vec2::new(-3., -2.), Vec2::new(0., 2.), Vec2::new(3., -2.)]
        };
        painter.add(egui::Shape::convex_polygon(
            v.map(|d| fold_rect.center() + d).to_vec(),
            MUTED,
            Stroke::NONE,
        ));
    }
    let c = Pos2::new(name_rect.left() + 8., rect.center().y);
    let tint = match kind {
        "camera" => Color32::from_rgb(161, 187, 209),
        "model" => Color32::from_rgb(164, 184, 158),
        "light" => Color32::from_rgb(251, 211, 121),
        _ => MUTED,
    };
    let icon = Stroke::new(1f32, tint);
    match kind {
        "light" => {
            painter.circle_stroke(c, 3., icon);
            for d in [Vec2::X, -Vec2::X, Vec2::Y, -Vec2::Y] {
                painter.line_segment([c + d * 4., c + d * 6.], icon);
            }
        }
        "camera" => {
            painter.rect_stroke(
                Rect::from_center_size(c, Vec2::new(10., 7.)),
                1.,
                icon,
                egui::StrokeKind::Inside,
            );
            painter.circle_stroke(c, 2., icon);
        }
        "model" => {
            painter.add(egui::Shape::closed_line(
                vec![
                    c + Vec2::new(0., -5.),
                    c + Vec2::new(5., -2.),
                    c + Vec2::new(5., 3.),
                    c + Vec2::new(0., 6.),
                    c + Vec2::new(-5., 3.),
                    c + Vec2::new(-5., -2.),
                ],
                icon,
            ));
        }
        _ => {
            painter.rect_stroke(
                Rect::from_center_size(c, Vec2::new(10., 7.)),
                1.,
                icon,
                egui::StrokeKind::Inside,
            );
        }
    }
    let at = Pos2::new(name_rect.left() + 19., rect.center().y);
    painter.with_clip_rect(name_rect).text(
        at,
        Align2::LEFT_CENTER,
        label,
        TextStyle::Body.resolve(ui.style()),
        if visible.is_some_and(|(_, on)| !on) {
            MUTED
        } else {
            TEXT
        },
    );
    TreeRow {
        fold,
        visibility,
        name,
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
struct EditorSettings {
    grid: bool,
    camera_gizmo: bool,
    viewport_hints: bool,
    project_panel: bool,
    project_layout: ProjectLayout,
    invert_vertical: bool,
    orbit_speed: f32,
    ui_scale: f32,
    antialiasing: Antialiasing,
}
impl Default for EditorSettings {
    fn default() -> Self {
        Self {
            grid: true,
            camera_gizmo: true,
            viewport_hints: false,
            project_panel: true,
            project_layout: ProjectLayout::default(),
            invert_vertical: false,
            orbit_speed: 1.,
            ui_scale: 1.,
            antialiasing: Antialiasing::default(),
        }
    }
}
impl EditorSettings {
    fn sync(&self, ctx: &egui::Context, viewport: &mut Viewport) {
        style_editor(ctx, self.ui_scale.clamp(0.8, 1.5));
        viewport.grid = self.grid;
        viewport.scene_camera = self.camera_gizmo;
        viewport.hints = self.viewport_hints;
        viewport.invert_vertical = self.invert_vertical;
        viewport.orbit_speed = self.orbit_speed.clamp(0.3, 3.);
    }
}
fn panel(fill: Color32, x: i8, y: i8) -> egui::Frame {
    egui::Frame::NONE
        .fill(fill)
        .inner_margin(Margin::symmetric(x, y))
        .stroke(Stroke::new(1f32, BORDER))
}
pub fn section_frame() -> egui::Frame {
    panel(Color32::from_gray(43), 9, 8).corner_radius(6)
}

fn settings_section(ui: &mut egui::Ui, title: &str, body: impl FnOnce(&mut egui::Ui)) {
    section_frame().show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 6.;
        ui.label(RichText::new(title).strong().color(Color32::from_rgb(155, 199, 240)));
        ui.separator();
        body(ui);
    });
}

fn setting_row(ui: &mut egui::Ui, label: &str, control: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.label(label);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), control);
    });
}

fn setting_switch(ui: &mut egui::Ui, label: &str, value: &mut bool) {
    let row = ui.horizontal(|ui| {
        ui.label(label);
        ui.allocate_space(Vec2::new(32., 20.));
    });
    let rect = row.response.rect.with_max_x(ui.max_rect().right());
    let mut response = ui.interact(rect, ui.make_persistent_id(label), Sense::click());
    if response.clicked() {
        *value = !*value;
        response.mark_changed();
    }
    response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, *value, label));
    let right = rect.right_center();
    let track = Rect::from_center_size(right - Vec2::new(16., 0.), Vec2::new(32., 18.));
    let color = if *value { Color32::from_rgb(67, 128, 189) } else { Color32::from_gray(78) };
    ui.painter().rect_filled(track, 9., if response.hovered() { color.gamma_multiply(1.2) } else { color });
    let offset = ui.ctx().animate_bool(response.id, *value) * 14. - 7.;
    ui.painter().circle_filled(track.center() + Vec2::new(offset, 0.), 6., TEXT);
}

fn style_editor(ctx: &egui::Context, scale: f32) {
    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = Vec2::new(5., 4.);
    style.spacing.button_padding = Vec2::new(7., 3.);
    style.spacing.interact_size.y = 21.;
    style
        .text_styles
        .insert(TextStyle::Heading, FontId::proportional(15. * scale));
    style
        .text_styles
        .insert(TextStyle::Body, FontId::proportional(13. * scale));
    style
        .text_styles
        .insert(TextStyle::Button, FontId::proportional(13. * scale));
    style.text_styles.insert(
        TextStyle::Monospace,
        FontId::new(12. * scale, FontFamily::Monospace),
    );
    let mut visual = egui::Visuals::dark();
    visual.window_fill = PANEL;
    visual.panel_fill = PANEL;
    visual.faint_bg_color = HEADER;
    visual.extreme_bg_color = CANVAS;
    visual.override_text_color = Some(TEXT);
    visual.selection.bg_fill = ACCENT;
    visual.selection.stroke = Stroke::new(1f32, Color32::from_gray(201));
    visual.widgets.noninteractive.bg_stroke = Stroke::new(1f32, BORDER);
    for (widget, fill) in [
        (&mut visual.widgets.inactive, Color32::from_gray(51)),
        (&mut visual.widgets.hovered, Color32::from_gray(62)),
        (&mut visual.widgets.active, Color32::from_gray(72)),
    ] {
        widget.corner_radius = CornerRadius::same(2);
        widget.bg_fill = fill;
        widget.weak_bg_fill = fill;
        widget.bg_stroke = Stroke::NONE;
        widget.expansion = 0.;
    }
    style.visuals = visual;
    ctx.set_style(style);
}
pub struct Editor {
    viewport: Viewport,
    styled: bool,
    initial_selection: bool,
    browser: ProjectBrowser,
    root_collapsed: bool,
    settings_open: bool,
    settings: EditorSettings,
    settings_dirty: bool,
    pub open: bool,
    pub paused: bool,
    selected: BTreeSet<String>,
    collapsed: BTreeSet<String>,
    renaming: bool,
    clean: bool,
    plugin: Option<String>,
    component_clipboard: Option<(String, crate::plugins::Component)>,
    pending_light_edit: Option<Value>,
    pub message: String,
}
impl Default for Editor {
    fn default() -> Self {
        Self {
            viewport: Viewport::default(),
            styled: false,
            initial_selection: false,
            browser: ProjectBrowser::default(),
            root_collapsed: false,
            settings_open: false,
            settings: EditorSettings::default(),
            settings_dirty: false,
            open: false,
            paused: false,
            selected: BTreeSet::new(),
            collapsed: BTreeSet::new(),
            renaming: false,
            clean: false,
            plugin: None,
            component_clipboard: None,
            pending_light_edit: None,
            message: String::new(),
        }
    }
}
fn apply(p: &mut Project, op: Value, status: &mut String) -> Option<String> {
    match p.edit(&op) {
        Ok(v) => {
            status.clear();
            v.as_str().map(str::to_owned)
        }
        Err(e) => {
            *status = e.to_string();
            None
        }
    }
}
impl Editor {
    pub fn new(root: &Path, open: bool) -> Self {
        let mut editor = Self {
            open,
            ..Self::default()
        };
        let path = root.join("editor-settings.json");
        if path.exists() {
            match crate::project::read(&path)
                .and_then(|v| serde_json::from_value(v).map_err(Into::into))
            {
                Ok(settings) => editor.settings = settings,
                Err(e) => editor.message = format!("Настройки редактора: {e}"),
            }
        }
        editor
    }

    pub fn antialiasing(&self) -> Antialiasing {
        self.settings.antialiasing
    }

    fn select(&mut self, id: String) {
        self.selected.clear();
        self.selected.insert(id);
        self.browser.inspect_animation = false;
        self.plugin = None;
    }

    fn create_menu(&mut self, ui: &mut egui::Ui, op: &mut Option<Value>) {
        if ui
            .button("Пустая группа")
            .on_hover_text("Общий родитель для объектов сцены")
            .clicked()
        {
            *op = Some(json!({"op":"add","object":{"type":"group","name":"Группа"}}));
            ui.close_menu();
        }
        if ui
            .add_enabled(
                !self.selected.is_empty(),
                egui::Button::new("Сгруппировать выделенные"),
            )
            .clicked()
        {
            *op = Some(json!({"op":"group","ids":self.selected}));
            ui.close_menu();
        }
    }

    fn scene_panel(
        &mut self,
        ui: &mut egui::Ui,
        p: &Project,
        op: &mut Option<Value>,
        draws: &[Draw],
    ) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Иерархия").strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.menu_button("Создать", |ui| self.create_menu(ui, op));
            });
        });
        ui.separator();
        egui::ScrollArea::vertical().id_salt("tree").show(ui, |ui| {
            let root = tree_row(
                ui,
                "scene_root",
                0,
                "Сцена",
                Some(self.root_collapsed),
                None,
                "scene",
                self.selected.is_empty(),
            );
            if root.name.clicked() {
                self.browser.inspect_animation = false;
                self.selected.clear();
                self.plugin = None;
            }
            if root.fold.clicked() {
                self.root_collapsed = !self.root_collapsed;
            }
            root.name.context_menu(|ui| self.create_menu(ui, op));
            if root.name.dnd_hover_payload::<String>().is_some()
                && let Some(id) = root.name.dnd_release_payload::<String>()
            {
                *op = Some(json!({"op":"reparent","id":*id}));
            }
            if let Some(file) = root.name.dnd_release_payload::<FileDrag>()
                && let Some(edit) = file.scene_op(p, None, None, &mut self.message)
            {
                *op = Some(edit);
            }
            if self.root_collapsed {
                return;
            }
            let mut queue = p
                .scene
                .objects
                .iter()
                .rev()
                .filter(|o| o.parent.is_none())
                .map(|o| (0, o))
                .collect::<Vec<_>>();
            while let Some((depth, o)) = queue.pop() {
                let children: Vec<_> = p
                    .scene
                    .objects
                    .iter()
                    .rev()
                    .filter(|c| c.parent.as_ref() == Some(&o.id))
                    .collect();
                let collapsed = self.collapsed.contains(&o.id);
                let (_, visible) = p.scene.world(o);
                let row = tree_row(
                    ui,
                    &o.id,
                    depth + 1,
                    &o.name,
                    (!children.is_empty()).then_some(collapsed),
                    Some((o.visible, visible)),
                    &o.kind,
                    self.selected.contains(&o.id),
                );
                if row.fold.clicked() && !children.is_empty() {
                    if collapsed {
                        self.collapsed.remove(&o.id);
                    } else {
                        self.collapsed.insert(o.id.clone());
                    }
                }
                if row.visibility.clicked() {
                    *op = Some(json!({"op":"update","id":o.id,"patch":{"visible":!o.visible}}));
                }
                if row.name.double_clicked() {
                    self.select(o.id.clone());
                    self.focus(p, &o.id, draws);
                } else if row.name.clicked() {
                    let inspecting_clip = self.browser.inspect_animation;
                    self.browser.inspect_animation = false;
                    if ui.input(|i| i.modifiers.ctrl) {
                        if !self.selected.insert(o.id.clone()) {
                            self.selected.remove(&o.id);
                        }
                        self.plugin = None;
                    } else if self.selected.contains(&o.id) && !inspecting_clip {
                        self.selected.clear();
                        self.plugin = None;
                    } else {
                        self.select(o.id.clone());
                    }
                }
                row.name.dnd_set_drag_payload(o.id.clone());
                if row.name.dnd_hover_payload::<String>().is_some()
                    || row.name.dnd_hover_payload::<FileDrag>().is_some()
                {
                    ui.painter().rect_stroke(
                        row.name.rect,
                        0.,
                        Stroke::new(1f32, ACCENT),
                        egui::StrokeKind::Inside,
                    );
                }
                if row.name.dnd_hover_payload::<String>().is_some()
                    && let Some(id) = row
                        .name
                        .dnd_release_payload::<String>()
                        .filter(|id| **id != o.id)
                {
                    let before = ui
                        .input(|i| i.pointer.hover_pos())
                        .is_some_and(|p| p.y < row.name.rect.top() + 5.);
                    *op = Some(if before {
                        json!({"op":"reparent","id":*id,"parent":o.parent,"before":o.id})
                    } else {
                        json!({"op":"reparent","id":*id,"parent":o.id})
                    });
                    if !before {
                        self.collapsed.remove(&o.id);
                    }
                }
                if let Some(file) = row.name.dnd_release_payload::<FileDrag>()
                    && let Some(edit) = file.scene_op(p, Some(&o.id), None, &mut self.message)
                {
                    self.collapsed.remove(&o.id);
                    *op = Some(edit);
                }
                row.name.context_menu(|ui| {
                    if ui.button("В кадр").clicked() {
                        self.focus(p, &o.id, draws);
                        ui.close_menu();
                    }
                    if ui.button("Переименовать").clicked() {
                        self.select(o.id.clone());
                        self.renaming = true;
                        ui.close_menu();
                    }
                    if ui.button("Сгруппировать").clicked() {
                        let ids = if self.selected.contains(&o.id) {
                            self.selected.clone()
                        } else {
                            BTreeSet::from([o.id.clone()])
                        };
                        *op = Some(json!({"op":"group","ids":ids}));
                        ui.close_menu();
                    }
                    if o.kind != "camera" {
                        for (label, kind) in [("Дублировать", "duplicate"), ("Удалить", "remove")]
                        {
                            if ui.button(label).clicked() {
                                *op = Some(json!({"op":kind,"id":o.id}));
                                ui.close_menu();
                            }
                        }
                    }
                    if o.parent.is_some() && ui.button("В корень").clicked() {
                        *op = Some(json!({"op":"reparent","id":o.id}));
                        ui.close_menu();
                    }
                });
                if !self.collapsed.contains(&o.id) {
                    queue.extend(children.into_iter().map(|child| (depth + 1, child)));
                }
            }
            let blank = ui.allocate_response(Vec2::new(ui.available_width(), 18.), Sense::click());
            blank.context_menu(|ui| self.create_menu(ui, op));
        });
    }

    fn focus(&mut self, p: &Project, id: &str, draws: &[Draw]) {
        if let Ok(o) = p.scene.get(id) {
            self.viewport.through_camera = false;
            if let Some((center, radius)) = draws
                .iter()
                .find(|draw| draw.id == id && draw.avatar.static_bounds.is_some())
                .and_then(|draw| bounds(std::slice::from_ref(draw)))
            {
                self.viewport.target = center;
                self.viewport.distance = radius * 3.1;
                return;
            }
            self.viewport.target = crate::viewport::displayed_world(p, o, draws).w_axis.truncate()
                + if o.kind == "model" {
                    Vec3::Y * 0.55
                } else {
                    Vec3::ZERO
                };
            self.viewport.distance = if o.kind == "camera" { 2.1 } else { 3. };
        }
    }

    fn save_settings(&mut self, root: &Path) {
        if std::mem::take(&mut self.settings_dirty)
            && let Err(e) = crate::project::save(&root.join("editor-settings.json"), &self.settings)
        {
            self.message = format!("Настройки редактора: {e}");
        }
    }

    pub fn finish_light_edit(&mut self, p: &mut Project) {
        p.light_preview = None;
        if let Some(op) = self.pending_light_edit.take() {
            apply(p, op, &mut self.message);
        }
    }

    pub fn show(
        &mut self,
        ctx: &egui::Context,
        p: &mut Project,
        runtime: &mut crate::runtime::Runtime,
        renderer: Arc<Mutex<Renderer>>,
        draws: &[Draw],
        effect: Option<Value>,
    ) {
        if ctx.input(|i| i.viewport().close_requested()) {
            self.viewport.end_gesture();
            self.finish_light_edit(p);
            self.save_settings(&p.root);
            runtime.preview("", None);
            self.paused = false;
            self.open = false;
            return;
        }
        if !self.styled {
            self.settings.sync(ctx, &mut self.viewport);
            self.styled = true;
        }
        if self.selected.is_empty() && !self.initial_selection {
            self.initial_selection = true;
            if let Some(model) = p.scene.objects.iter().find(|o| o.kind == "model") {
                self.select(model.id.clone());
            }
        }
        let (external_paths, external_hover) = ctx.input(|i| {
            let paths: Vec<_> = i.raw.dropped_files.iter().filter_map(|file| file.path.clone()).collect();
            let hover = !paths.is_empty() || !i.raw.hovered_files.is_empty();
            (paths, hover)
        });
        let external_point = external_hover.then(|| editor_project::system_cursor(ctx)).flatten();
        let mut import_folder = None;
        let mut scene_drop = None;
        let mut import_status = String::new();
        let mut op = None;
        let mut move_shortcut = false;
        let paste_requested = crate::windows::file_paste_requested(ctx.input(|i| i.viewport().focused == Some(true)));
        if !ctx.wants_keyboard_input() && !self.browser.has_focus(ctx) {
            if let Some(id) = self.selected.iter().chain(draws.iter().map(|d| &d.id))
                .find(|id| runtime.playing(id).is_some())
            {
                let (frame, total, _, _) = runtime.timeline(id);
                ctx.input_mut(|i| {
                    if total == 0 || !i.modifiers.is_none() || !i.focused {
                        return;
                    }
                    let toggle = i.events.iter().any(|e| matches!(e, egui::Event::Key {
                        key: Key::Space, pressed: true, repeat: false, ..
                    }));
                    i.consume_key(egui::Modifiers::NONE, Key::Space);
                    if toggle {
                        self.paused = !self.paused;
                    }
                    let back = i.count_and_consume_key(egui::Modifiers::NONE, Key::ArrowLeft);
                    let forward = i.count_and_consume_key(egui::Modifiers::NONE, Key::ArrowRight);
                    if back + forward > 0 {
                        self.paused = true;
                        runtime.seek(id, (frame + forward).saturating_sub(back).min(total));
                    }
                });
            }
            let mut focus = None;
            ctx.input(|i| {
                if i.key_pressed(Key::Escape) {
                    self.clean = !self.clean;
                }
                if i.key_pressed(Key::F2) {
                    self.renaming = true;
                }
                move_shortcut = i.key_pressed(Key::W);
                for (k, t) in [
                    (Key::Q, Tool::Select),
                    (Key::E, Tool::Rotate),
                    (Key::R, Tool::Scale),
                ] {
                    if i.key_pressed(k) {
                        self.viewport.tool = t;
                    }
                }
                if i.key_pressed(Key::Z) && i.modifiers.ctrl {
                    op = Some(json!({"op":if i.modifiers.alt{"redo"}else{"undo"}}));
                }
                if i.key_pressed(Key::A) && i.modifiers.ctrl {
                    self.browser.inspect_animation = false;
                    self.selected = p.scene.objects.iter().map(|o| o.id.clone()).collect();
                }
                if i.key_pressed(Key::Delete) || i.modifiers.ctrl && i.key_pressed(Key::D) {
                    let kind = if i.key_pressed(Key::Delete) {
                        "remove"
                    } else {
                        "duplicate"
                    };
                    let ops: Vec<_> = self
                        .selected
                        .iter()
                        .filter(|id| {
                            p.scene.get(id).is_ok_and(|o| {
                                o.kind != "camera"
                                    && !o.parent.as_ref().is_some_and(|p| self.selected.contains(p))
                            })
                        })
                        .map(|id| json!({"op":kind,"id":id}))
                        .collect();
                    op = Some(json!({"op":"batch","operations":ops}));
                }
                if i.key_pressed(Key::F) {
                    focus = self.selected.first().cloned();
                }
            });
            if let Some(id) = focus {
                self.focus(p, &id, draws);
            }
        }

        if !self.clean {
            egui::TopBottomPanel::top("tools")
                .frame(panel(HEADER, 8, 5))
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        for (tool, key, label) in Tool::ITEMS {
                            let on = self.viewport.tool == tool;
                            let markup = RichText::new(format!("{label}  {key}")).color(if on {
                                Color32::WHITE
                            } else {
                                TEXT
                            });
                            let button = egui::Button::new(markup)
                                .selected(on)
                                .min_size(Vec2::new(0., 24.));
                            if ui
                                .add(button)
                                .on_hover_text(format!("{label} ({key})"))
                                .clicked()
                            {
                                self.viewport.tool = tool;
                            }
                        }
                        ui.add_space(4.);
                        ui.separator();
                        for (kind, label) in [("mod", "Моды сцены"), ("effect", "Эффекты сцены")]
                        {
                            ui.menu_button(label, |ui| {
                                crate::plugins::selector(
                                    ui,
                                    p,
                                    kind,
                                    &mut self.plugin,
                                    &mut self.message,
                                );
                            });
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Настройки").clicked() {
                                self.settings_open = !self.settings_open;
                            }
                            let camera_visible = p
                                .scene
                                .objects
                                .iter()
                                .find(|o| o.kind == "camera")
                                .is_some_and(|o| p.scene.world(o).1);
                            if !camera_visible {
                                self.viewport.through_camera = false;
                            }
                            ui.add_enabled_ui(camera_visible, |ui| {
                                ui.toggle_value(&mut self.viewport.through_camera, "Через камеру")
                            });
                        });
                    });
                });

            if self.settings.project_panel {
                let id = egui::Id::new("project");
                if self.plugin.is_some() {
                    self.browser.inspect_animation = false;
                }
                let layout = &mut self.settings.project_layout;
                let before = layout.clone();
                let response = egui::TopBottomPanel::bottom(id)
                    .resizable(true)
                    .default_height(layout.height)
                    .height_range(180.0..=480.0)
                    .frame(panel(PANEL, 8, 7))
                    .show(ctx, |ui| {
                        self.browser.show(
                            layout,
                            ui,
                            p,
                            &mut self.message,
                            &mut op,
                            renderer.clone(),
                            self.selected
                                .first()
                                .filter(|_| self.selected.len() == 1)
                                .map(String::as_str),
                            external_point,
                            paste_requested,
                        )
                    });
                if self.browser.inspect_animation {
                    self.plugin = None;
                }
                if external_point.is_some_and(|at| response.response.rect.contains(at)) {
                    import_folder = response.inner;
                }
                if ctx
                    .read_response(id.with("__resize"))
                    .is_some_and(|handle| handle.dragged())
                {
                    layout.height = response.response.rect.height().clamp(116., 410.);
                }
                self.settings_dirty |= *layout != before;
            }
            egui::SidePanel::left("scene")
                .resizable(true)
                .default_width(228.)
                .width_range(170.0..=355.0)
                .frame(panel(PANEL, 6, 6))
                .show(ctx, |ui| self.scene_panel(ui, p, &mut op, draws));
            egui::SidePanel::right("inspect")
                .resizable(true)
                .default_width(262.)
                .width_range(220.0..=350.0)
                .frame(panel(PANEL, 9, 7))
                .show(ctx, |ui| {
                    ui.heading("Инспектор");
                    ui.separator();
                    egui::ScrollArea::vertical()
                        .id_salt(("inspector", self.selected.first(), &self.plugin))
                        .show(ui, |ui| {
                            if self.settings.project_panel && self.browser.animation_inspector(ui) {
                                return;
                            }
                            if let Some(name) = self.plugin.clone().filter(|k| p.definitions[k].is_object()) {
                                ui.horizontal(|ui| {
                                    crate::plugins::toggle_control(
                                        ui,
                                        p,
                                        &name,
                                        &mut self.message,
                                        "Включено",
                                    );
                                    if ui.small_button("К объекту").clicked() {
                                        self.plugin = None;
                                    }
                                });
                                if let Some(edit) = crate::plugins::inspector(ui, p, &name) {
                                    op = Some(edit);
                                }
                                return;
                            }
                            let Some(o) = self.selected.first().and_then(|id| p.scene.get(id).ok())
                            else {
                                ui.heading("Сцена");
                                ui.label("Настройки по умолчанию для моделей и камеры");
                                for kind in ["mod", "effect"] {
                                    crate::plugins::selector(
                                        ui,
                                        p,
                                        kind,
                                        &mut self.plugin,
                                        &mut self.message,
                                    );
                                }
                                return;
                            };
                            let o = p.display_object(o);
                            let mut patch = json!({});
                            ui.label(
                                RichText::new(match o.kind.as_str() {
                                    "model" => "Модель",
                                    "camera" => "Камера",
                                    "light" => "Свет",
                                    _ => "Группа",
                                })
                                .color(MUTED),
                            );
                            let mut name = o.name.clone();
                            let name_input = ui.add_sized(
                                [ui.available_width(), 30.],
                                egui::TextEdit::singleline(&mut name)
                                    .font(FontId::proportional(16.)),
                            );
                            if std::mem::take(&mut self.renaming) {
                                name_input.request_focus();
                            }
                            if name_input.changed() {
                                patch["name"] = json!(name);
                            }
                            ui.add_space(8.);
                            ui.label(RichText::new("Трансформация").strong());
                            let model = crate::viewport::ModelTransform::current(p, o, draws);
                            for (k, label, mut vec) in [
                                ("position", "Позиция", model.map_or(o.position, |m| m.position)),
                                ("rotation", "Поворот", model.map_or(o.rotation, |m| m.rotation)),
                                ("scale", "Масштаб", o.scale),
                            ] {
                                if o.kind == "camera" && k == "scale" {
                                    continue;
                                }
                                ui.label(RichText::new(label).color(MUTED));
                                ui.horizontal(|ui| {
                                    let width = (ui.available_width()
                                        - 2. * ui.spacing().item_spacing.x)
                                        / 3.;
                                    for (i, x) in vec.iter_mut().enumerate() {
                                        if model.is_some() && x.abs() < 0.0005 {
                                            *x = 0.;
                                        }
                                        if ui
                                            .add_sized(
                                                [width.max(34.), 25.],
                                                egui::DragValue::new(x)
                                                    .prefix(["X ", "Y ", "Z "][i])
                                                    .max_decimals(3)
                                                    .speed(if k == "rotation" { 1. } else { 0.01 }),
                                            )
                                            .changed()
                                        {
                                            patch[k] = Value::Null;
                                        }
                                    }
                                });
                                if patch.get(k).is_some() {
                                    if let Some(model) = model {
                                        model.edit(o, k, vec, &mut patch);
                                    } else {
                                        patch[k] = json!(vec);
                                    }
                                }
                            }
                            if o.kind == "model" {
                                ui.add_space(7.);
                                ui.separator();
                                if !o.file.as_deref().is_some_and(is_obj) {
                                    let mut apply=o.fields.get("applyRootMotion")==Some(&Value::Bool(true));
                                    if ui.checkbox(&mut apply,"Apply Root Motion").on_hover_text("Переносить незапечённое движение на объект и его дочерние объекты. Выключение возвращает исходный трансформ.").changed(){
                                        patch["applyRootMotion"]=json!(apply);
                                    }
                                }
                                for (k, label, selected) in [
                                    ("file", "Модель", &o.file),
                                    ("animation", "Базовая анимация", &o.animation),
                                ] {
                                    if k == "animation" && o.file.as_deref().is_some_and(is_obj) {
                                        continue;
                                    }
                                    ui.label(RichText::new(label).color(MUTED));
                                    egui::ComboBox::from_id_salt(k)
                                        .width(ui.available_width())
                                        .selected_text(
                                            selected
                                                .as_deref()
                                                .and_then(|s| s.rsplit('/').next())
                                                .unwrap_or("—"),
                                        )
                                        .show_ui(ui, |ui| {
                                            if ui
                                                .selectable_label(selected.is_none(), "—")
                                                .clicked()
                                            {
                                                patch[k] = Value::Null;
                                            }
                                            for f in p
                                                .assets
                                                .keys()
                                                .filter(|f| is_model(f) == (k == "file"))
                                            {
                                                if ui
                                                    .selectable_label(
                                                        selected.as_ref() == Some(f),
                                                        f,
                                                    )
                                                    .clicked()
                                                {
                                                    patch[k] = json!(f);
                                                }
                                            }
                                        });
                                }
                            }
                            if o.kind == "light" {
                                ui.separator();
                                ui.label(RichText::new("Источник света").strong());
                                egui::ComboBox::from_id_salt("light_type")
                                    .selected_text(if o.is_point_light() {
                                        "Точечный"
                                    } else {
                                        "Направленный"
                                    })
                                    .show_ui(ui, |ui| {
                                        for (kind, label) in
                                            [("point", "Точечный"), ("directional", "Направленный")]
                                        {
                                            if ui
                                                .selectable_label(
                                                    o.is_point_light() == (kind == "point"),
                                                    label,
                                                )
                                                .clicked()
                                            {
                                                patch["lightType"] = json!(kind);
                                            }
                                        }
                                    });
                                ui.horizontal(|ui| {
                                    ui.label("Цвет");
                                    let mut color = o.light_color();
                                    if ui.color_edit_button_rgb(&mut color).changed() {
                                        patch["color"] = json!(color);
                                    }
                                });
                                let world = p.scene.world_preview(o, p.light_preview.as_ref()).0;
                                let cone = o.light_cone(world);
                                let depth_scale = cone.as_ref().map_or(1., |c| c.basis.z_axis.length());
                                for (key, label, default, range, speed, suffix) in [
                                    ("intensity", "Интенсивность", 1., 0. ..=20., 0.05, ""),
                                    ("range", if o.is_point_light() { "Радиус" } else { "Дальность" }, DEFAULT_LIGHT_RANGE, 0.01..=1000., 0.05, " м"),
                                    (
                                        "coneAngle", "Угол луча по X", DEFAULT_CONE_ANGLE,
                                        CONE_ANGLE_RANGE, 1., "°",
                                    ),
                                ] {
                                    if key == "coneAngle" && o.is_point_light() {
                                        continue;
                                    }
                                    ui.horizontal(|ui| {
                                        ui.label(label);
                                        let local = o.number(key, default);
                                        let scaled = |v: f32| match (key, &cone) {
                                            ("range", Some(_)) => v * depth_scale,
                                            ("coneAngle", Some(c)) => c.scaled_angle(v),
                                            _ => v,
                                        };
                                        let mut value = scaled(local);
                                        let range = scaled(*range.start())..=scaled(*range.end());
                                        if ui
                                            .add(
                                                egui::DragValue::new(&mut value)
                                                    .range(range)
                                                    .speed(speed)
                                                    .suffix(suffix),
                                            )
                                            .changed()
                                        {
                                            patch[key] = json!(match (key, &cone) {
                                                ("range", Some(_)) => (value / depth_scale).clamp(0.01, 1000.),
                                                ("coneAngle", Some(c)) => c.local_angle(value).clamp(1., 170.),
                                                _ => value,
                                            });
                                        }
                                    });
                                }
                                if let Some(cone) = cone {
                                    let [width, height] = cone.radii().map(|r| r.length() * 2.);
                                    ui.label(RichText::new(format!("Сечение на {:.2} м", cone.depth())).color(MUTED));
                                    ui.label(format!("X  {width:.2} м     Y  {height:.2} м"));
                                } else if !o.is_point_light() {
                                    ui.label("При нулевом масштабе луч выключен");
                                }
                            }
                            if o.kind == "camera" {
                                ui.add_space(7.);
                                ui.separator();
                                ui.label(RichText::new("Кадр").strong());
                                for (k, label, d) in [
                                    ("fov", "Угол обзора", 30.),
                                    ("near", "Ближняя плоскость", 0.05),
                                    ("far", "Дальняя плоскость", 100.),
                                    ("frameWidth", "Ширина", 1.),
                                    ("frameHeight", "Высота", 1.),
                                ] {
                                    let mut v = o.number(k, d);
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new(label).color(MUTED));
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if ui
                                                    .add_sized(
                                                        [62., 25.],
                                                        egui::DragValue::new(&mut v).speed(0.02),
                                                    )
                                                    .changed()
                                                {
                                                    patch[k] = json!(v);
                                                }
                                            },
                                        );
                                    });
                                }
                                if ui.button("Подогнать под модели").clicked() {
                                    if let Some((center, radius)) = bounds(draws) {
                                        patch["position"] =
                                            json!([center.x, center.y, center.z + radius * 2.7]);
                                        patch["rotation"] = json!([0, 0, 0]);
                                        patch["framed"] = json!(true);
                                    }
                                }
                            }
                            if patch.as_object().is_some_and(|m| !m.is_empty()) {
                                op = Some(json!({"op":"update","id":o.id,"patch":patch}));
                            }
                            ui.push_id(&o.id, |ui| {
                                crate::plugins::components(
                                    ui,
                                    p,
                                    o,
                                    &mut self.component_clipboard,
                                    &mut op,
                                );
                            });
                        });
                });
        }

        if (!self.clean || self.paused) && let Some(id) = self.selected.iter()
            .chain(draws.iter().map(|d| &d.id)).find(|id| runtime.playing(id).is_some()) {
            egui::TopBottomPanel::bottom("scene_playback").exact_height(76.).show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 3.;
                let name = runtime.playing(id).unwrap_or("").to_owned();
                let short = |n: &str| std::path::Path::new(n).file_stem()
                    .unwrap_or_default().to_string_lossy().to_string();
                egui::ComboBox::from_id_salt("clip_select").selected_text(short(&name)).show_ui(ui, |ui| {
                    if ui.selectable_label(false, "Авто").clicked() { runtime.preview(id, None); self.paused = false; }
                    for (n,path) in &p.assets {
                        if path.extension().and_then(|v| v.to_str()).is_some_and(|s|
                            matches!(s.to_ascii_lowercase().as_str(),"anim"|"fbx"|"unitymotion"))
                            && ui.selectable_label(n == &name, short(n)).on_hover_text(n).clicked() {
                            runtime.preview(id, Some(n.clone()));
                        }
                    }
                });
                let (frame,total,time,duration) = runtime.timeline(id);
                let mut next = frame;
                ui.horizontal(|ui| {
                    if ui.button(if self.paused { "▶ play" } else { "Ⅱ pause" }).clicked() {
                        self.paused = !self.paused;
                    }
                    if ui.button("◀").on_hover_text("Предыдущий кадр").clicked() { next = frame.saturating_sub(1); }
                    if ui.button("▶").on_hover_text("Следующий кадр").clicked() { next = (frame+1).min(total); }
                    ui.label(format!("frame {frame}/{total}   {time:.2}/{duration:.2}s"));
                });
                ui.add(egui::Slider::new(&mut next, 0..=total).show_value(false).text("timeline"));
                if next != frame { self.paused = true; runtime.seek(id, next); }
            });
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(CANVAS))
            .show(ctx, |ui| {
                let (select, edit, drop) = self.viewport.show(
                    ui,
                    ViewportInput {
                        project: p,
                        renderer: renderer.clone(),
                        draws,
                        effect,
                        selected: self.selected.first().map(String::as_str),
                        clean: self.clean,
                        move_shortcut,
                        external_drop: external_point.filter(|_| !external_paths.is_empty()),
                    },
                );
                if let Some(next) = select {
                    match next {
                        Some(id) => self.select(id),
                        None => {
                            self.selected.clear();
                            self.browser.inspect_animation = false;
                            self.plugin = None;
                        }
                    }
                }
                if edit.is_some() {
                    op = edit;
                }
                scene_drop = drop;
            });
        if let Some(file) = egui::DragAndDrop::payload::<FileDrag>(ctx)
            && editor_project::system_cursor(ctx).is_some_and(|at| !ctx.screen_rect().contains(at))
        {
            editor_project::start_export(ctx, p, &file, &mut self.message);
            self.browser.invalidate();
        }
        let mut imported = Vec::new();
        if !external_paths.is_empty() {
            imported = editor_project::import_files(p, &external_paths, import_folder.as_deref(), false, &mut import_status);
            self.browser.invalidate();
        }
        if let Some(drop) = scene_drop {
            let files = drop.file.as_deref().into_iter().chain(&imported);
            let mut operations = Vec::new();
            for file in files {
                let mut error = String::new();
                if let Some(edit) = file.scene_op(p, drop.target.as_deref(), Some(drop.position), &mut error) {
                    operations.push(edit);
                } else if !error.is_empty() {
                    if !import_status.is_empty() {
                        import_status.push('\n');
                    }
                    import_status.push_str(&error);
                }
            }
            match operations.len() {
                0 => {}
                1 => op = operations.pop(),
                _ => op = Some(json!({"op":"batch","operations":operations})),
            }
        }
        let pointer_down =
            ctx.input(|i| i.pointer.primary_down() && i.viewport().focused != Some(false));
        let continues_drag = op.as_ref().zip(self.pending_light_edit.as_ref())
            .is_some_and(|(edit, previous)| edit["id"] == previous["id"]);
        if let Some(edit) = op.as_ref()
            && (pointer_down || continues_drag)
            && edit["op"] == "update"
            && edit["id"].as_str().and_then(|id| p.scene.get(id).ok())
                .is_some_and(|o| o.kind == "light")
            && edit["patch"].as_object().is_some_and(|patch| {
                patch.keys().all(|key| {
                    matches!(key.as_str(), "position" | "rotation" | "scale" | "range" | "coneAngle")
                })
            })
        {
            if self.pending_light_edit.is_some() && !continues_drag {
                self.finish_light_edit(p);
            }
            match p.preview_light(edit) {
                Ok(()) => self.pending_light_edit = op.take(),
                Err(e) => self.message = e.to_string(),
            }
        }
        if op.is_some() || !pointer_down {
            self.finish_light_edit(p);
        }
        if let Some(op) = op {
            if op["op"] == "asset.move" {
                self.browser.invalidate();
            }
            if let Some(id) = apply(p, op, &mut self.message) {
                if !self.selected.contains(&id) {
                    self.select(id);
                    self.root_collapsed = false;
                }
            }
        }
        if !import_status.is_empty() {
            self.message = import_status;
        }
        if self.settings_open {
            let before = self.settings.clone();
            let mut reset = false;
            egui::Window::new("Настройки редактора")
                .open(&mut self.settings_open)
                .collapsible(false)
                .resizable(false)
                .default_width(410.)
                .vscroll(true)
                .show(ctx, |ui| {
                    ui.spacing_mut().item_spacing.y = 9.;
                    ui.spacing_mut().slider_width = 116.;
                    settings_section(ui, "Изображение", |ui| {
                        setting_row(ui, "Сглаживание краёв", |ui| {
                            let gpu = renderer.lock().unwrap();
                            egui::ComboBox::from_id_salt("antialiasing")
                                .width(135.)
                                .selected_text(self.settings.antialiasing.label())
                                .show_ui(ui, |ui| {
                                    for level in Antialiasing::LEVELS {
                                        ui.add_enabled_ui(gpu.supports_antialiasing(level), |ui| {
                                            ui.selectable_value(&mut self.settings.antialiasing, level, level.label());
                                        });
                                    }
                                })
                                .response
                                .on_hover_text("Для модели на рабочем столе, в редакторе и предпросмотре. Эффект PS1 сохраняет пиксельные края.");
                        });
                        setting_switch(ui, "Сетка", &mut self.settings.grid);
                        setting_switch(ui, "Камера и границы кадра", &mut self.settings.camera_gizmo);
                    });
                    settings_section(ui, "Управление камерой", |ui| {
                        setting_row(ui, "Скорость орбиты", |ui| {
                            ui.add(egui::Slider::new(&mut self.settings.orbit_speed, 0.3..=3.).step_by(0.1).suffix("×"));
                        });
                        setting_switch(ui, "Инверсия по вертикали", &mut self.settings.invert_vertical);
                        setting_switch(ui, "Подсказки управления", &mut self.settings.viewport_hints);
                    });
                    settings_section(ui, "Интерфейс", |ui| {
                        setting_switch(ui, "Панель проекта", &mut self.settings.project_panel);
                        setting_row(ui, "Размер текста", |ui| {
                            ui.add(egui::Slider::new(&mut self.settings.ui_scale, 0.8..=1.5).step_by(0.05).suffix("×"));
                        });
                    });
                    ui.horizontal(|ui| {
                        reset = ui.button("Сбросить настройки").clicked();
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(RichText::new("Автосохранение").small().color(MUTED));
                        });
                    });
                });
            if reset {
                self.settings = EditorSettings {
                    project_layout: self.settings.project_layout.clone(),
                    ..EditorSettings::default()
                };
            }
            if self.settings != before {
                renderer.lock().unwrap().antialiasing = self.settings.antialiasing;
                self.settings.sync(ctx, &mut self.viewport);
                self.settings_dirty = true;
            }
        }
        if self.settings_dirty && !ctx.input(|i| i.pointer.primary_down()) {
            self.save_settings(&p.root);
        }
        if !self.message.is_empty() {
            egui::Area::new(egui::Id::new("editor_status"))
                .anchor(Align2::RIGHT_BOTTOM, Vec2::new(-8., -8.))
                .order(egui::Order::Foreground)
                .show(ctx, |ui| {
                    panel(HEADER, 8, 5).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(self.message.as_str())
                                    .color(Color32::from_rgb(239, 185, 158)),
                            );
                            if ui.small_button("Закрыть").clicked() {
                                self.message.clear();
                            }
                        });
                    });
                });
        }
    }
}
pub fn bounds(draws: &[Draw]) -> Option<(Vec3, f32)> {
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = -min;
    for d in draws {
        if let Some((lo, hi)) = d.avatar.static_bounds {
            for x in [lo.x, hi.x] {
                for y in [lo.y, hi.y] {
                    for z in [lo.z, hi.z] {
                        let v = d.model.transform_point3(Vec3::new(x, y, z));
                        min = min.min(v);
                        max = max.max(v);
                    }
                }
            }
        }
        for i in d.avatar.rig.human.values() {
            let v = (d.model * d.pose[*i]).w_axis.truncate();
            min = min.min(v);
            max = max.max(v);
        }
    }
    min.is_finite()
        .then(|| ((min + max) * 0.5, (max - min).length().max(0.1) * 0.6))
}
