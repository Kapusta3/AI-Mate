use crate::{asset_preview::AssetPreview, editor, project::Project, render::Renderer, windows};
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime},
};

#[derive(Clone)]
pub struct FileDrag {
    pub id: String,
    pub path: PathBuf,
}

impl FileDrag {
    pub fn asset(&self) -> Option<&str> {
        self.id.strip_prefix("assets/")
    }

    pub fn is_light(&self) -> bool {
        is_asset_light(&self.id, &self.path)
    }

    pub fn scene_op(
        &self,
        project: &Project,
        target: Option<&str>,
        position: Option<glam::Vec3>,
        status: &mut String,
    ) -> Option<Value> {
        let parent = target.filter(|_| position.is_none());
        let mut op = if self.is_light() {
            create_light(&self.path, parent, status)?
        } else {
            let key = asset_key(project, &self.id)?;
            if crate::avatar::is_model(key) {
                created_model(key, parent)
            } else {
                let model = project.scene.get(target?).ok()?;
                if model.kind != "model" || !model.file.as_deref().is_some_and(|file| is_vrm(Path::new(file))) {
                    return None;
                }
                return Some(json!({"op":"update","id":model.id,"patch":{"animation":key}}));
            }
        };
        if let Some(position) = position {
            let height = op["object"]["position"][1].as_f64().unwrap_or(0.);
            op["object"]["position"] = json!([position.x, height, position.z]);
        }
        Some(op)
    }

    pub fn export(&self, project: &Project, shift: bool) -> anyhow::Result<()> {
        let can_move = self.asset().is_some() && !project.scene.objects.iter().any(|o| {
            [&o.file, &o.animation].into_iter().flatten().any(|key| {
                project.asset(key).is_some_and(|path| path == &self.path)
            })
        });
        windows::export_drag(&self.path, shift && can_move)
    }
}

fn is_light(path: &Path) -> bool {
    path.file_name().is_some_and(|name| name.to_string_lossy().to_ascii_lowercase().ends_with(".light.json"))
}

pub fn system_cursor(ctx: &egui::Context) -> Option<Pos2> {
    let origin = ctx.input(|i| i.viewport().inner_rect)?.min;
    let point = windows::cursor();
    let scale = ctx.pixels_per_point();
    Some(Pos2::new(point.x as f32 / scale, point.y as f32 / scale) - origin.to_vec2())
}

pub fn start_export(ctx: &egui::Context, p: &Project, drag: &FileDrag, status: &mut String) {
    if windows::down() {
        egui::DragAndDrop::clear_payload(ctx);
        ctx.stop_dragging();
        if let Err(error) = drag.export(p, ctx.input(|i| i.modifiers.shift)) {
            *status = error.to_string();
        }
    }
}

pub fn import_files(
    p: &mut Project,
    sources: &[PathBuf],
    folder: Option<&str>,
    duplicate_in_place: bool,
    status: &mut String,
) -> Vec<FileDrag> {
    let mut files = Vec::new();
    let mut errors = Vec::new();
    for source in sources {
        match import_file(&p.root, source, folder, duplicate_in_place) {
            Ok(file) => files.push(file),
            Err(error) => errors.push(format!("{} · {error}", source.display())),
        }
    }
    match crate::project::catalog(&p.root) {
        Ok(assets) => p.assets = assets,
        Err(error) => errors.push(error.to_string()),
    }
    *status = errors.join("\n");
    files
}

fn import_file(root: &Path, source: &Path, folder: Option<&str>, duplicate_in_place: bool) -> anyhow::Result<FileDrag> {
    use anyhow::{Context, ensure};
    let name = source.file_name().context("Ожидался файл")?;
    let canonical = source.canonicalize()?;
    ensure!(canonical.is_file(), "Ожидался файл");
    let assets = root.join("assets").canonicalize()?;
    let dest = match folder {
        Some(folder) => assets.join(folder),
        None => {
            let ext = source.extension().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
            let category = match ext.as_str() {
                "vrm" | "obj" => "models",
                "anim" | "fbx" | "unitymotion" => "animations",
                _ if is_light(source) => "lights",
                _ => "",
            };
            let dest = assets.join(category);
            fs::create_dir_all(&dest)?;
            dest
        }
    }.canonicalize()?;
    ensure!(dest.starts_with(&assets) && dest.is_dir(), "Папка вне assets");
    let name_text = name.to_string_lossy();
    let suffix = if is_light(source) { name_text.len() - ".light.json".len() }
        else { name_text.rfind('.').filter(|i| *i != 0).unwrap_or(name_text.len()) };
    let (stem, extension) = name_text.split_at(suffix);
    let mut target = dest.join(name);
    if target != canonical || duplicate_in_place {
        let mut temp = tempfile::NamedTempFile::new_in(&dest)?;
        std::io::copy(&mut fs::File::open(canonical)?, temp.as_file_mut())?;
        let mut number = 2;
        loop {
            match temp.persist_noclobber(&target) {
                Ok(_) => break,
                Err(error) if error.error.kind() == std::io::ErrorKind::AlreadyExists => {
                    temp = error.file;
                    target = dest.join(format!("{stem} ({number}){extension}"));
                    number += 1;
                }
                Err(error) => return Err(error.error.into()),
            }
        }
    }
    let relative = target.strip_prefix(&assets)?.to_string_lossy().replace('\\', "/");
    Ok(FileDrag { id: format!("assets/{relative}"), path: target })
}

pub fn create_light(path: &Path, parent: Option<&str>, status: &mut String) -> Option<Value> {
    let result = (|| -> anyhow::Result<Value> {
        let mut object: Value = serde_json::from_slice(&fs::read(path)?)?;
        anyhow::ensure!(object["type"] == "light", "Ожидался ассет источника света");
        object["parent"] = json!(parent);
        Ok(json!({"op":"add","object":object}))
    })();
    match result {
        Ok(op) => Some(op),
        Err(e) => {
            *status = format!("{} · {e}", path.display());
            None
        }
    }
}

struct FileEntry {
    path: PathBuf,
    kind: String,
    size: u64,
    modified: Option<SystemTime>,
}

fn is_asset_light(id: &str, path: &Path) -> bool {
    id.starts_with("assets/") && is_light(path)
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
enum FileSort {
    #[default]
    Name,
    Type,
    Size,
}

impl FileSort {
    fn label(self) -> &'static str {
        match self {
            Self::Name => "Имя",
            Self::Type => "Тип",
            Self::Size => "Размер",
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct ProjectLayout {
    pub height: f32,
    folder: String,
    preview_width: Option<f32>,
    tree_edge: Option<f32>,
    preview_vrm: Option<String>,
    file_sort: FileSort,
    file_sort_descending: bool,
}

impl Default for ProjectLayout {
    fn default() -> Self {
        Self {
            height: 218.,
            folder: "assets".into(),
            preview_width: None,
            tree_edge: None,
            preview_vrm: None,
            file_sort: FileSort::Name,
            file_sort_descending: false,
        }
    }
}

impl ProjectLayout {
    fn select_file_sort(&mut self, sort: FileSort) {
        self.file_sort_descending = self.file_sort == sort && !self.file_sort_descending;
        self.file_sort = sort;
    }

    fn file_sort_label(&self, sort: FileSort) -> String {
        let label = sort.label();
        if self.file_sort == sort {
            let direction = if self.file_sort_descending { "по убыванию" } else { "по возрастанию" };
            format!("{label} · {direction}")
        } else {
            label.into()
        }
    }
}
fn is_animation_file(path: &Path) -> bool {
    path.extension().is_some_and(|ext| {
        ["fbx", "anim", "unitymotion"].iter().any(|kind| ext.eq_ignore_ascii_case(kind))
    })
}

fn is_vrm(path: &Path) -> bool {
    path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("vrm"))
}

#[derive(Default)]
struct FileSelection {
    ids: BTreeSet<String>,
    anchor: Option<String>,
}

impl FileSelection {
    fn primary(&self) -> Option<&str> {
        self.anchor.as_ref().filter(|id| self.ids.contains(*id))
            .or_else(|| self.ids.first()).map(String::as_str)
    }

    fn click(&mut self, id: &str, displayed: &[&str], modifiers: egui::Modifiers) {
        if modifiers.shift
            && let Some(anchor) = self.anchor.as_deref()
            && let Some(from) = displayed.iter().position(|key| *key == anchor)
            && let Some(to) = displayed.iter().position(|key| *key == id)
        {
            if !modifiers.ctrl {
                self.ids.clear();
            }
            self.ids.extend(displayed[from.min(to)..=from.max(to)].iter().map(|key| (*key).to_owned()));
        } else {
            if !modifiers.ctrl {
                self.ids.clear();
            }
            if !self.ids.remove(id) {
                self.ids.insert(id.to_owned());
            }
            self.anchor = Some(id.to_owned());
        }
    }
}

struct Marquee {
    start: Pos2,
    initial: BTreeSet<String>,
    toggle: bool,
}

impl Marquee {
    fn selection<'a>(&self, ids: impl Iterator<Item = &'a str>) -> BTreeSet<String> {
        let mut selected = self.initial.clone();
        for id in ids {
            if !self.toggle || !selected.remove(id) {
                selected.insert(id.to_owned());
            }
        }
        selected
    }
}

type BrowserCatalog = (BTreeSet<String>, BTreeMap<String, FileEntry>);

pub struct ProjectBrowser {
    scan: Option<std::thread::JoinHandle<BrowserCatalog>>,
    search: String,
    folders: BTreeSet<String>,
    files: BTreeMap<String, FileEntry>,
    last_scan: Option<Instant>,
    selected_folder: Option<String>,
    pub inspect_animation: bool,
    selection: FileSelection,
    marquee: Option<Marquee>,
    rename: Option<(String, String)>,
    new_folder: Option<(String, String)>,
    preview: AssetPreview,
}
impl Default for ProjectBrowser {
    fn default() -> Self {
        Self {
            search: String::new(),
            folders: BTreeSet::new(),
            files: BTreeMap::new(),
            last_scan: None,
            scan: None,
            selected_folder: None,
            inspect_animation: false,
            selection: FileSelection::default(),
            marquee: None,
            rename: None,
            new_folder: None,
            preview: AssetPreview::default(),
        }
    }
}
fn column_drag(ui: &mut egui::Ui, id: &str, rect: Rect) -> f32 {
    let handle = ui
        .interact(rect, ui.id().with(id), Sense::drag())
        .on_hover_and_drag_cursor(egui::CursorIcon::ResizeHorizontal);
    let color = if handle.hovered() || handle.dragged() {
        editor::ACCENT
    } else {
        ui.visuals().widgets.noninteractive.bg_stroke.color
    };
    ui.painter()
        .vline(rect.center().x, rect.y_range(), Stroke::new(1_f32, color));
    handle.drag_delta().x
}

fn catalog(root: &Path) -> BrowserCatalog {
    let mut folders = BTreeSet::from([String::new()]);
    let mut files = BTreeMap::new();
    let mut pending = vec![root.to_owned()];
    while let Some(dir) = pending.pop() {
        let is_root = dir == root;
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let name = entry.file_name();
            if name.to_string_lossy().starts_with('.')
                || matches!(name.to_str(), Some("__pycache__" | "bin" | "obj"))
            {
                continue;
            }
            let Ok(rel) = path.strip_prefix(root) else {
                continue;
            };
            let rel = rel.to_string_lossy().replace('\\', "/");
            let project_directory = is_root
                && matches!(
                    name.to_str(),
                    Some("assets" | "mods" | "sdk")
                );
            if (kind.is_dir() || project_directory && path.is_dir())
                && (!is_root || project_directory)
            {
                folders.insert(rel);
                pending.push(path);
            } else if kind.is_file()
                && (!is_root
                    || matches!(
                        name.to_str(),
                        Some(
                            "scene.json"
                                | "config.json"
                                | "engine.json"
                                | "editor-settings.json"
                                | "README.md"
                                | "Cargo.toml"
                        )
                    ))
            {
                let info = entry.metadata().ok();
                let kind = if is_asset_light(&rel, &path) {
                    "Свет".into()
                } else {
                    path.extension().unwrap_or_default().to_string_lossy().to_uppercase()
                };
                files.insert(
                    rel,
                    FileEntry {
                        kind,
                        size: info.as_ref().map_or(0, |data| data.len()),
                        modified: info.and_then(|data| data.modified().ok()),
                        path,
                    },
                );
            }
        }
    }
    (folders, files)
}
fn tail(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}
fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(parent, _)| parent)
}
fn asset_folder(path: &str) -> Option<&str> {
    if path == "assets" {
        Some("")
    } else {
        path.strip_prefix("assets/")
    }
}

fn folder_drop(
    ui: &egui::Ui,
    row: &egui::Response,
    folder: &str,
    external: Option<Pos2>,
    destination: &mut String,
    op: &mut Option<Value>,
) {
    let system_hover = external.is_some_and(|point| ui.clip_rect().intersect(row.rect).contains(point));
    if system_hover {
        *destination = folder.into();
    }
    if system_hover || row.dnd_hover_payload::<FileDrag>().is_some_and(|file| file.asset().is_some()) {
        ui.painter().rect_stroke(row.rect, 0., Stroke::new(1_f32, editor::ACCENT), egui::StrokeKind::Inside);
    }
    if let Some(file) = row.dnd_release_payload::<FileDrag>()
        && let Some(key) = file.asset()
    {
        *op = Some(json!({"op":"asset.move","file":key,"folder":folder}));
    }
}

fn asset_key<'a>(project: &'a Project, id: &str) -> Option<&'a str> {
    let key = if let Some(relative) = id.strip_prefix("assets/") {
        relative
    } else {
        let (package, relative) = id.strip_prefix("mods/")?.split_once("/assets/")?;
        return project.assets.get_key_value(&format!("mods/{package}/{relative}"))
            .map(|(key, _)| key.as_str());
    };
    project.assets.get_key_value(key).map(|(key, _)| key.as_str())
}

pub fn created_model(file: &str, parent: Option<&str>) -> Value {
    let name = Path::new(file)
        .file_stem()
        .and_then(|p| p.to_str())
        .unwrap_or("Модель");
    json!({"op":"add","object":{"type":"model","file":file,"name":name,"parent":parent}})
}
fn folder_row(
    ui: &mut egui::Ui,
    key: &str,
    label: &str,
    depth: usize,
    selected: bool,
) -> egui::Response {
    let (_, rect) = ui.allocate_space(Vec2::new(ui.available_width(), 19.));
    let response = ui.interact(rect, ui.id().with(("folder", key)), Sense::click());
    let painter = ui.painter().with_clip_rect(rect);
    if selected || response.hovered() {
        painter.rect_filled(
            rect,
            1.,
            if selected {
                editor::ACCENT
            } else {
                Color32::from_gray(49)
            },
        );
    }
    let start = rect.left() + 8. + depth as f32 * 11.;
    let top = rect.center().y - 4.;
    painter.rect_filled(
        Rect::from_min_size(Pos2::new(start, top - 1.), Vec2::new(5., 3.)),
        1.,
        Color32::from_rgb(158, 145, 116),
    );
    painter.rect_filled(
        Rect::from_min_size(Pos2::new(start, top + 1.), Vec2::new(12., 8.)),
        1.,
        Color32::from_rgb(171, 157, 127),
    );
    painter.text(
        Pos2::new(start + 18., rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(12.),
        Color32::from_gray(223),
    );
    response
}

fn detail_row(
    ui: &mut egui::Ui,
    id: &str,
    label: &str,
    typ: &str,
    size: &str,
    selected: bool,
    is_folder: bool,
    draggable: bool,
) -> egui::Response {
    let (_, rect) = ui.allocate_space(Vec2::new(ui.available_width(), 21.));
    let sense = if draggable {
        Sense::click_and_drag()
    } else {
        Sense::click()
    };
    let hit = Rect::from_min_max(rect.min + Vec2::new(9., 0.), rect.max);
    let response = ui.interact(hit, ui.id().with(("details", id)), sense);
    let painter = ui.painter().with_clip_rect(rect);
    if selected || response.hovered() {
        painter.rect_filled(
            rect,
            1.,
            if selected {
                editor::ACCENT
            } else {
                Color32::from_gray(49)
            },
        );
    }
    let pos = rect.left_center() + Vec2::new(8., 0.);
    let icon = if is_folder {
        Color32::from_rgb(180, 157, 110)
    } else {
        Color32::from_rgb(150, 165, 182)
    };
    let width = if is_folder { 12. } else { 9. };
    let mark = Rect::from_center_size(
        pos + Vec2::new(5., 0.),
        Vec2::new(width, if is_folder { 9. } else { 12. }),
    );
    if is_folder {
        painter.rect_filled(mark, 1., icon);
        painter.rect_filled(
            Rect::from_min_size(mark.left_top() - Vec2::Y * 2., Vec2::new(5., 3.)),
            1.,
            icon,
        );
    } else {
        painter.rect_stroke(mark, 1., Stroke::new(1f32, icon), egui::StrokeKind::Inside);
        painter.line_segment(
            [
                mark.left_center() + Vec2::new(2., 0.),
                mark.right_center() - Vec2::new(2., 0.),
            ],
            Stroke::new(1f32, icon),
        );
    }
    let columns = rect.width() > 245.;
    let right = if columns {
        rect.right() - 148.
    } else {
        rect.right() - 20.
    };
    painter
        .with_clip_rect(Rect::from_min_max(
            pos + Vec2::new(17., -11.),
            Pos2::new(right, rect.bottom()),
        ))
        .text(
            pos + Vec2::new(17., 0.),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(12.5),
            Color32::from_gray(226),
        );
    if columns {
        painter.text(
            Pos2::new(rect.right() - 137., pos.y),
            Align2::LEFT_CENTER,
            typ,
            FontId::proportional(11.),
            editor::MUTED,
        );
        painter.text(
            Pos2::new(rect.right() - 26., pos.y),
            Align2::RIGHT_CENTER,
            size,
            FontId::proportional(11.),
            editor::MUTED,
        );
    }
    response
}

impl ProjectBrowser {
    fn focus_id() -> egui::Id {
        egui::Id::new("project_files_keyboard")
    }

    pub fn has_focus(&self, ctx: &egui::Context) -> bool {
        ctx.memory(|memory| memory.has_focus(Self::focus_id()))
    }

    pub fn animation_inspector(&mut self, ui: &mut egui::Ui) -> bool {
        if !self.inspect_animation || self.selection.ids.len() != 1 {
            return false;
        }
        let Some(file) = self.selection.primary().and_then(|id| self.files.get(id)) else {
            return false;
        };
        if !is_animation_file(&file.path) {
            return false;
        }
        if ui.small_button("К объекту").clicked() {
            self.inspect_animation = false;
        }
        self.preview.animation_inspector(ui, &file.path);
        true
    }

    pub fn invalidate(&mut self) {
        self.last_scan = None;
    }

    fn navigate(&mut self, layout: &mut ProjectLayout, folder: String) {
        if layout.folder != folder {
            self.selection = FileSelection::default();
            self.marquee = None;
        }
        self.selected_folder = None;
        layout.folder = folder;
        self.search.clear();
    }
    fn refresh(&mut self, p: &Project, layout: &mut ProjectLayout) {
        // Explicit edits always supersede any in-flight periodic scan.
        self.scan = None;
        self.apply_catalog(catalog(&p.root), layout);
    }

    fn poll_catalog(&mut self, p: &Project, layout: &mut ProjectLayout) {
        if self.last_scan.is_none() {
            self.refresh(p, layout);
        } else if let Some(scan) = &self.scan {
            if scan.is_finished() {
                let scan = self.scan.take().unwrap();
                if let Ok(snapshot) = scan.join() {
                    self.apply_catalog(snapshot, layout);
                } else {
                    self.last_scan = None;
                }
            }
        } else if self.last_scan.is_some_and(|t| t.elapsed() > Duration::from_secs(1)) {
            let root = p.root.clone();
            self.scan = std::thread::Builder::new().name("editor-catalog".into())
                .spawn(move || catalog(&root)).ok();
            self.last_scan = Some(Instant::now());
        }
    }

    fn apply_catalog(&mut self, snapshot: BrowserCatalog, layout: &mut ProjectLayout) {
        (self.folders, self.files) = snapshot;
        self.last_scan = Some(Instant::now());
        if !self.folders.contains(&layout.folder) {
            layout.folder = if self.folders.contains("assets") {
                "assets".into()
            } else {
                String::new()
            };
        }
        self.selection.ids.retain(|id| self.files.contains_key(id));
        if self.selection.anchor.as_ref().is_some_and(|id| !self.files.contains_key(id)) {
            self.selection.anchor = None;
        }
    }

    fn recycle(&self, p: &Project, ids: &BTreeSet<String>) -> anyhow::Result<()> {
        use anyhow::{Context, ensure};
        let assets = p.root.join("assets").canonicalize()?;
        let paths = ids
            .iter()
            .map(|id| {
                ensure!(id.starts_with("assets/"), "Удаление доступно для файлов в assets");
                let file = self.files.get(id).context("Файл не найден")?;
                let path = file.path.canonicalize().with_context(|| id.clone())?;
                ensure!(
                    path.starts_with(&assets) && fs::symlink_metadata(&file.path)?.is_file(),
                    "Ожидался файл в assets · {id}"
                );
                Ok(path)
            })
            .collect::<anyhow::Result<Vec<_>>>()?;
        windows::recycle_files(&paths)
    }

    pub fn show(
        &mut self,
        layout: &mut ProjectLayout,
        ui: &mut egui::Ui,
        p: &mut Project,
        status: &mut String,
        op: &mut Option<Value>,
        renderer: Arc<Mutex<Renderer>>,
        model: Option<&str>,
        external: Option<Pos2>,
        paste_requested: bool,
    ) -> Option<String> {
        self.poll_catalog(p, layout);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Проект").strong());
            ui.separator();
            if ui
                .add_enabled(!layout.folder.is_empty(), egui::Button::new("Вверх"))
                .on_hover_text("Родительская папка")
                .clicked()
            {
                let folder = parent(&layout.folder).into();
                self.navigate(layout, folder);
            }
            ui.label(
                RichText::new(if layout.folder.is_empty() {
                    "ai-mate"
                } else {
                    &layout.folder
                })
                .color(editor::MUTED),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.add(
                    egui::TextEdit::singleline(&mut self.search)
                        .hint_text("Найти файл")
                        .desired_width(170.),
                ).changed() {
                    self.selected_folder = None;
                    self.selection = FileSelection::default();
                }
            });
        });
        ui.separator();
        let body = ui.available_rect_before_wrap();
        let mut destination = external.and_then(|_| asset_folder(&layout.folder)).unwrap_or("").to_owned();
        let width = body.width().max(0.);
        let gap = 12_f32.min(width / 4.);
        let content_width = width - 2. * gap;
        let min_preview = 180_f32.min(content_width * 0.35);
        let min_tree = 85_f32.min(content_width * 0.25);
        let min_files = 110_f32.min(content_width * 0.3);
        let default_preview = (width * 0.26).clamp(200., 340.);
        let default_tree = (width * 0.17).clamp(113., 208.);
        let tree_edge = layout
            .tree_edge
            .unwrap_or(default_preview + default_tree)
            .clamp(min_preview + min_tree, content_width - min_files);
        let preview_width = layout
            .preview_width
            .unwrap_or(default_preview)
            .clamp(min_preview, tree_edge - min_tree);
        let column = |left, right| {
            Rect::from_min_max(
                Pos2::new(body.left() + left, body.top()),
                Pos2::new(body.left() + right, body.bottom()),
            )
        };
        let preview_rect = column(0., preview_width);
        let tree_rect = column(preview_width + gap, tree_edge + gap);
        let files_rect = column(tree_edge + 2. * gap, width);
        let preview_drag = column_drag(
            ui,
            "preview_resize",
            column(preview_width, preview_width + gap),
        );
        let tree_drag = column_drag(
            ui,
            "tree_resize",
            column(tree_edge + gap, tree_edge + 2. * gap),
        );
        if preview_drag != 0. {
            layout.preview_width =
                Some((preview_width + preview_drag).clamp(min_preview, tree_edge - min_tree));
            ui.ctx().request_repaint();
        }
        if tree_drag != 0. {
            layout.preview_width = Some(preview_width);
            layout.tree_edge = Some(
                (tree_edge + tree_drag).clamp(preview_width + min_tree, content_width - min_files),
            );
            ui.ctx().request_repaint();
        }
        let selected = self
            .selection.primary()
            .and_then(|id| self.files.get(id))
            .map(|entry| (entry.path.clone(), entry.modified));
        let is_animation = selected.as_ref().is_some_and(|(path, _)| is_animation_file(path));
        let mut next_folder = None;
        let mut recycle = None;
        let column_ui = |ui: &mut egui::Ui, id: &str, rect: Rect| {
            let mut child = ui.new_child(egui::UiBuilder::new().id_salt(id).max_rect(rect));
            child.set_clip_rect(ui.clip_rect().intersect(rect));
            child
        };
        {
            let ui = &mut column_ui(ui, "preview", preview_rect);
            let mut rig = None;
            if is_animation {
                let target = model
                    .and_then(|id| p.scene.get(id).ok())
                    .filter(|object| object.kind == "model")
                    .and_then(|object| {
                        let file = p.asset(object.file.as_deref()?)?;
                        is_vrm(file).then_some((object, file))
                    });
                let animation = self.selection.primary().and_then(|id| asset_key(p, id));
                let mut vrms = p.assets.iter().filter(|(_, file)| is_vrm(file));
                if layout.preview_vrm.as_ref().is_some_and(|key| {
                    !p.assets.get(key).is_some_and(|file| is_vrm(file))
                }) {
                    layout.preview_vrm = None;
                }
                egui::TopBottomPanel::bottom(ui.id().with("preview_actions"))
                    .show_separator_line(false)
                    .frame(egui::Frame::NONE.inner_margin(egui::Margin {
                        top: 4,
                        ..egui::Margin::ZERO
                    }))
                    .show_inside(ui, |ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let action = target.zip(animation);
                            let button = ui.add_enabled(action.is_some(), egui::Button::new("Применить"));
                            let button = match (target, animation) {
                                (Some((object, _)), Some(_)) => {
                                    button.on_hover_text(format!("Применить к модели «{}»", object.name))
                                }
                                (None, _) => button.on_disabled_hover_text("Выберите одну VRM-модель на сцене"),
                                (_, None) => button.on_disabled_hover_text("Анимация отсутствует в каталоге проекта"),
                            };
                            if button.clicked() && let Some(((object, _), animation)) = action {
                                *op = Some(json!({"op":"update","id":object.id,"patch":{"animation":animation}}));
                            }
                            let selected_vrm = layout.preview_vrm.as_deref().unwrap_or("Авто");
                            let tooltip = format!("VRM для предпросмотра · {selected_vrm}");
                            egui::ComboBox::from_id_salt("preview_vrm")
                                .selected_text(tail(selected_vrm).trim_end_matches(".vrm"))
                                .width(ui.available_width())
                                .truncate()
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(&mut layout.preview_vrm, None, "Авто · модель сцены");
                                    for (key, _) in vrms.clone() {
                                        ui.selectable_value(&mut layout.preview_vrm, Some(key.clone()), key);
                                    }
                                })
                                .response
                                .on_hover_text(tooltip);
                        });
                    });
                rig = layout
                    .preview_vrm
                    .as_ref()
                    .and_then(|key| p.assets.get(key))
                    .or_else(|| target.map(|(_, file)| file))
                    .or_else(|| vrms.next().map(|(_, file)| file));
            }
            self.preview.show(
                ui,
                selected.as_ref().map(|(path, _)| path.as_path()),
                selected.as_ref().and_then(|(_, modified)| *modified),
                rig.map(PathBuf::as_path),
                renderer,
                &p.config,
            );
        }
        {
            let ui = &mut column_ui(ui, "folders", tree_rect);
                egui::ScrollArea::vertical().id_salt("folder_tree").max_width(tree_rect.width()).show(ui,|ui|{
                    for folder in &self.folders{
                        let depth=if folder.is_empty(){0}else{folder.bytes().filter(|b|*b==b'/').count()+1};
                        let name=if folder.is_empty(){"ai-mate"}else{tail(folder)};
                        let row=folder_row(ui,folder,name,depth,layout.folder==*folder);
                        if row.clicked(){next_folder=Some(folder.clone());}
                        if let Some(dest)=asset_folder(folder){
                            row.context_menu(|ui|{
                                if ui.button("Новая папка…").clicked(){self.new_folder=Some((folder.clone(),"Новая папка".into()));ui.close_menu();}
                            });
                            folder_drop(ui, &row, dest, external, &mut destination, op);
                        }
                    }
                });
        }
        {
            let ui = &mut column_ui(ui, "files", files_rect);
                let focus = ui.interact(files_rect, Self::focus_id(), Sense::focusable_noninteractive());
                let sort_columns = [FileSort::Name, FileSort::Type, FileSort::Size];
                if ui.available_width() > 245. {
                    let (_, header) = ui.allocate_space(Vec2::new(ui.available_width(), 19.));
                    let edges = [header.left(), header.right() - 145., header.right() - 92., header.right() - 20.];
                    for (i, sort) in sort_columns.into_iter().enumerate() {
                        let rect = Rect::from_min_max(
                            Pos2::new(edges[i], header.top()),
                            Pos2::new(edges[i + 1], header.bottom()),
                        );
                        let response = ui.interact(rect, ui.id().with(("file_sort", i)), Sense::click());
                        let active = layout.file_sort == sort;
                        response.widget_info(|| egui::WidgetInfo::labeled(
                            egui::WidgetType::Button, ui.is_enabled(), layout.file_sort_label(sort),
                        ));
                        let (x, align) = if sort == FileSort::Size {
                            let arrow_space = if active { 11. } else { 0. };
                            (rect.right() - 6. - arrow_space, Align2::RIGHT_CENTER)
                        } else {
                            (rect.left() + 8., Align2::LEFT_CENTER)
                        };
                        let color = if response.hovered() || response.has_focus() { Color32::WHITE } else { editor::MUTED };
                        let text_rect = ui.painter().text(
                            Pos2::new(x, rect.center().y), align, sort.label(), FontId::proportional(11.), color,
                        );
                        if active {
                            let center = Pos2::new(text_rect.right() + 6., rect.center().y);
                            let tip = if layout.file_sort_descending { 2. } else { -2. };
                            let stroke = Stroke::new(1.2_f32, color);
                            let apex = center + Vec2::new(0., tip);
                            ui.painter().line_segment([center + Vec2::new(-3., -tip), apex], stroke);
                            ui.painter().line_segment([apex, center + Vec2::new(3., -tip)], stroke);
                        }
                        if response.clicked() {
                            layout.select_file_sort(sort);
                        }
                    }
                } else {
                    ui.menu_button("Сортировка", |ui| {
                        for sort in sort_columns {
                            if ui.selectable_label(sort == layout.file_sort, layout.file_sort_label(sort)).clicked() {
                                layout.select_file_sort(sort);
                                ui.close_menu();
                            }
                        }
                    });
                }
                ui.separator();
                let query = self.search.trim().to_lowercase();
                let mut entries: Vec<_> = self.files.iter().filter(|(id, _)| {
                    if query.is_empty() { parent(id) == layout.folder }
                    else { id.to_lowercase().contains(&query) }
                }).collect();
                entries.sort_by_cached_key(|(id, file)| {
                    let (kind, size) = match layout.file_sort {
                        FileSort::Name => ("", 0),
                        FileSort::Type => (file.kind.as_str(), 0),
                        FileSort::Size => ("", file.size),
                    };
                    (kind, size, tail(id).to_lowercase(), *id)
                });
                if layout.file_sort_descending {
                    entries.reverse();
                }
                let mut folders: Vec<_> = self.folders.iter()
                    .filter(|dir| !dir.is_empty() && parent(dir) == layout.folder)
                    .collect();
                folders.sort_by_cached_key(|dir| tail(dir).to_lowercase());
                if layout.file_sort == FileSort::Name && layout.file_sort_descending {
                    folders.reverse();
                }
                let displayed: Vec<_> = entries.iter().map(|(id, _)| id.as_str()).collect();
                let click_modifiers = ui.input(|i| {
                    i.events.iter().rev().find_map(|event| match event {
                        egui::Event::PointerButton { button: egui::PointerButton::Primary, pressed: false, modifiers, .. } => Some(*modifiers),
                        _ => None,
                    }).unwrap_or(i.modifiers)
                });
                let mut file_rows = Vec::new();
                let mut folder_rows = Vec::new();
                let list = egui::ScrollArea::vertical().id_salt("project_files").drag_to_scroll(false).show(ui,|ui|{
                    let up = (!layout.folder.is_empty()).then(|| ("::up", "..", parent(&layout.folder)));
                    for (key, label, folder) in up.into_iter().chain(folders.into_iter().map(|dir| (dir.as_str(), tail(dir), dir.as_str()))) {
                        let selected = self.selected_folder.as_deref() == Some(key);
                        let mut row = detail_row(ui, key, label, "Папка", "", selected, true, false);
                        if key == "::up" {
                            row = row.on_hover_text("В родительскую папку");
                        }
                        folder_rows.push(row.rect);
                        if row.clicked() {
                            focus.request_focus();
                            self.selection = FileSelection::default();
                            self.selected_folder = Some(key.to_owned());
                        }
                        if row.double_clicked() {
                            next_folder = Some(folder.to_owned());
                        }
                        if let Some(dest) = asset_folder(folder) {
                            folder_drop(ui, &row, dest, external, &mut destination, op);
                        }
                    }
                    for (id,file) in entries {
                        let asset = asset_key(p, id);
                        if let Some((renamed,name))=self.rename.as_mut().filter(|(renamed,_)|renamed==id){
                            let r=ui.text_edit_singleline(name);
                            if !r.has_focus(){r.request_focus();}
                            if ui.input(|i|i.key_pressed(egui::Key::Enter)){
                                if let Some(file)=renamed.strip_prefix("assets/"){*op=Some(json!({"op":"asset.move","file":file,"folder":parent(file),"name":name}));}
                                self.rename=None;
                            }else if ui.input(|i|i.key_pressed(egui::Key::Escape)){self.rename=None;}
                            continue;
                        }
                        let title=tail(id);
                        let drag = FileDrag { id: id.clone(), path: file.path.clone() };
                        let light = drag.is_light();
                        let selected=self.selection.ids.contains(id);
                        let size=format!("{:.1} КБ",file.size as f64/1024.);
                        let row=detail_row(ui,id,title,&file.kind,&size,selected,false,true);
                        let label_width = ui.painter().layout_no_wrap(title.into(), FontId::proportional(12.5), Color32::WHITE).size().x;
                        let export_left = row.rect.right() - 20.;
                        let label_right = (row.rect.left() + 30. + label_width)
                            .min(if row.rect.width() > 236. { row.rect.right() - 148. } else { export_left });
                        let label = Rect::from_min_max(row.rect.min, Pos2::new(label_right, row.rect.bottom()));
                        let export_area = Rect::from_min_max(Pos2::new(export_left, row.rect.top()), row.rect.max);
                        file_rows.push((id.as_str(), row.rect, label, export_area));
                        if row.clicked() {
                            focus.request_focus();
                            self.inspect_animation = is_animation_file(&file.path);
                            self.selection.click(id, &displayed, click_modifiers);
                        }
                        if row.drag_started_by(egui::PointerButton::Primary)
                            && ui.input(|i| i.pointer.press_origin().is_some_and(|at| label.contains(at)))
                        {
                            focus.request_focus();
                            if !selected {
                                self.selection.click(id, &displayed, egui::Modifiers::NONE);
                            }
                            egui::DragAndDrop::set_payload(ui.ctx(), drag.clone());
                        }
                        if row.double_clicked() && !click_modifiers.ctrl && !click_modifiers.shift {
                            if light {*op=create_light(&file.path,None,status);}
                            else if let Some(key)=asset.filter(|key| crate::avatar::is_model(key)){*op=Some(created_model(key,None));}
                            else{windows::open_file(&file.path,false);}
                        }
                        row.context_menu(|ui|{
                            if light && ui.button("Добавить на сцену").clicked(){*op=create_light(&file.path,None,status);ui.close_menu();}
                            if drag.asset().is_some() && ui.button("Переименовать…").clicked(){self.rename=Some((id.clone(),title.into()));ui.close_menu();}
                            if ui.button("Открыть файл").clicked(){windows::open_file(&file.path,false);ui.close_menu();}
                            if ui.button("Открыть с помощью…").clicked(){windows::open_file(&file.path,true);ui.close_menu();}
                            if ui.button("Показать в Проводнике").clicked(){let _=std::process::Command::new("explorer.exe").arg(format!("/select,{}",file.path.display())).spawn();ui.close_menu();}
                            if ui.button("Копировать путь").clicked(){ui.ctx().copy_text(file.path.display().to_string());ui.close_menu();}
                            if drag.asset().is_some()
                                && ui.add(egui::Button::new("В корзину").shortcut_text("Delete")).clicked()
                            {
                                recycle = Some(if selected && self.selection.ids.iter().all(|id| id.starts_with("assets/")) {
                                    self.selection.ids.clone()
                                } else {
                                    BTreeSet::from([id.clone()])
                                });
                                focus.request_focus();
                                ui.close_menu();
                            }
                        });
                        if selected||row.contains_pointer() {
                            let rect=Rect::from_center_size(row.rect.right_center()-Vec2::new(10.,0.),Vec2::new(20.,20.));
                            let export=ui.interact(rect,ui.id().with(("export",id)),Sense::drag()).on_hover_text("В Проводник · перетащить; Shift — переместить свободный файл");
                            let point=rect.center();
                            let painter=ui.painter();
                            let color=if export.hovered(){Color32::WHITE}else{editor::MUTED};
                            painter.line_segment([point+Vec2::new(-3.,3.),point+Vec2::new(3.,-3.)],Stroke::new(1f32,color));
                            painter.line_segment([point+Vec2::new(-1.,-3.),point+Vec2::new(3.,-3.)],Stroke::new(1f32,color));
                            painter.line_segment([point+Vec2::new(3.,-3.),point+Vec2::new(3.,1.)],Stroke::new(1f32,color));
                            if export.drag_started_by(egui::PointerButton::Primary) {
                                start_export(ui.ctx(), p, &drag, status);
                                self.last_scan = None;
                            }
                        }
                    }
                });
                let pane = list.inner_rect.intersect(ui.clip_rect());
                let (point, press, down) = ui.input(|i| (
                    i.pointer.interact_pos(),
                    i.events.iter().find_map(|event| match event {
                        egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: true, modifiers } => Some((*pos, *modifiers)),
                        _ => None,
                    }),
                    i.pointer.primary_down(),
                ));
                if self.rename.is_none() && ui.rect_contains_pointer(pane)
                    && let Some((press, modifiers)) = press.filter(|(at, _)| pane.contains(*at))
                {
                    focus.request_focus();
                    if !file_rows.iter().any(|(_, _, label, export)| label.contains(press) || export.contains(press))
                        && !folder_rows.iter().any(|rect| rect.contains(press))
                    {
                        self.selected_folder = None;
                        self.marquee = Some(Marquee {
                            start: press,
                            initial: if modifiers.ctrl || modifiers.shift {
                                self.selection.ids.clone()
                            } else {
                                self.selection.anchor = None;
                                BTreeSet::new()
                            },
                            toggle: modifiers.ctrl,
                        });
                    }
                }
                if let Some(marquee) = &self.marquee {
                    let rect = point.map_or(Rect::NOTHING, |end| Rect::from_two_pos(marquee.start, end).intersect(pane));
                    let moved = point.is_some_and(|end| end.distance(marquee.start) > 3.);
                    if moved || !down && !file_rows.iter().any(|(_, row, _, _)| row.contains(marquee.start)) {
                        self.selection.ids = marquee.selection(file_rows.iter().filter_map(|(id, row, _, _)| {
                            (moved && rect.intersects(*row)).then_some(*id)
                        }));
                        self.selection.anchor = self.selection.ids.first().cloned();
                    }
                    if moved && down {
                        ui.painter().rect_filled(rect, 0., editor::ACCENT.gamma_multiply(0.35));
                        ui.painter().rect_stroke(rect, 0., Stroke::new(1_f32, editor::ACCENT), egui::StrokeKind::Inside);
                    }
                    if !down {
                        self.marquee = None;
                    }
                }
                if focus.has_focus() && self.rename.is_none() {
                    if ui.input(|i| i.events.iter().any(|event| matches!(event,
                        egui::Event::Key { key: egui::Key::A, pressed: true, modifiers, .. } if modifiers.ctrl
                    ))) {
                        self.selection.ids = displayed.iter().map(|id| (*id).to_owned()).collect();
                    }
                    if ui.input(|i| i.events.iter().any(|event| matches!(event, egui::Event::Copy))) {
                        let paths: Vec<_> = self.selection.ids.iter().filter_map(|id| self.files.get(id))
                            .map(|file| file.path.clone()).collect();
                        if let Err(error) = windows::copy_file_paths(&paths) {
                            *status = format!("Не удалось скопировать файлы · {error}");
                        }
                    }
                    if !self.selection.ids.is_empty()
                        && self.selection.ids.iter().all(|id| id.starts_with("assets/"))
                        && ui.input(|i| i.events.iter().any(|event| matches!(event,
                            egui::Event::Key { key: egui::Key::Delete, pressed: true, repeat: false, modifiers, .. }
                                if modifiers.is_none()
                        )))
                    {
                        recycle = Some(self.selection.ids.clone());
                    }
                }
        }
        if let Some(ids) = recycle {
            let result = self.recycle(p, &ids);
            self.refresh(p, layout);
            *status = result.err().map_or_else(String::new, |error| format!("Удаление файлов · {error:#}"));
            match crate::project::catalog(&p.root) {
                Ok(assets) => p.assets = assets,
                Err(error) => {
                    if !status.is_empty() {
                        status.push('\n');
                    }
                    status.push_str(&error.to_string());
                }
            }
        }
        if let Some(folder) = asset_folder(&layout.folder)
            && ui.input(|i| i.pointer.any_released() && i.pointer.interact_pos().is_some_and(|at| files_rect.contains(at)))
            && let Some(file) = egui::DragAndDrop::take_payload::<FileDrag>(ui.ctx())
            && let Some(key) = file.asset()
        {
            *op = Some(json!({"op":"asset.move","file":key,"folder":folder}));
        }
        if !self.selection.ids.is_empty() {
            self.selected_folder = None;
        } else {
            self.inspect_animation = false;
        }
        ui.advance_cursor_after_rect(body);
        if let Some(next) = next_folder {
            self.navigate(layout, next);
            ui.memory_mut(|memory| memory.request_focus(Self::focus_id()));
        }
        if paste_requested && self.has_focus(ui.ctx()) && self.rename.is_none() {
            match windows::clipboard_file_paths() {
                Ok(paths) if !paths.is_empty() => {
                    let folder = asset_folder(&layout.folder).unwrap_or_default();
                    let pasted = import_files(p, &paths, Some(folder), true, status);
                    if !pasted.is_empty() {
                        if asset_folder(&layout.folder).is_none() {
                            self.navigate(layout, "assets".into());
                        }
                        self.search.clear();
                        self.selection = FileSelection {
                            anchor: pasted.first().map(|file| file.id.clone()),
                            ids: pasted.into_iter().map(|file| file.id).collect(),
                        };
                        self.invalidate();
                    }
                }
                Ok(_) => {}
                Err(error) => *status = format!("Не удалось вставить файлы · {error}"),
            }
        }
        if self.new_folder.is_some() {
            let mut closed = false;
            egui::Window::new("Новая папка проекта")
                .collapsible(false)
                .resizable(false)
                .show(ui.ctx(), |ui| {
                    let (parent, name) = self.new_folder.as_mut().unwrap();
                    ui.text_edit_singleline(name);
                    ui.horizontal(|ui| {
                        if ui.button("Создать").clicked() {
                            let name = name.trim();
                            if name.is_empty()
                                || matches!(name, "." | "..")
                                || name.contains(['\\', '/', ':', '\0'])
                            {
                                *status = "Недопустимое имя папки".into();
                            } else {
                                match fs::create_dir(p.root.join(parent.as_str()).join(name)) {
                                    Ok(()) => {
                                        layout.folder = format!("{parent}/{name}");
                                        self.last_scan = None;
                                        closed = true;
                                    }
                                    Err(e) => *status = e.to_string(),
                                }
                            }
                        }
                        if ui.button("Отмена").clicked() {
                            closed = true;
                        }
                    });
                });
            if closed {
                self.new_folder = None;
            }
        }
        external.map(|_| destination)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_selection_combines_ranges_individual_items_and_marquee() {
        let files = ["a", "b", "c", "d", "e"];
        let mut selection = FileSelection::default();
        selection.click("d", &files, egui::Modifiers::NONE);
        selection.click("b", &files, egui::Modifiers::SHIFT);
        assert_eq!(selection.ids, ["b", "c", "d"].map(str::to_owned).into());
        selection.click("c", &files, egui::Modifiers::CTRL);
        assert_eq!(selection.ids, ["b", "d"].map(str::to_owned).into());
        let marquee = Marquee {
            start: Pos2::ZERO,
            initial: selection.ids,
            toggle: true,
        };
        assert_eq!(marquee.selection(["d", "e"].into_iter()), ["b", "e"].map(str::to_owned).into());
    }

    #[test]
    fn windows_shell_transfers_files_in_both_directions() -> anyhow::Result<()> {
        use ::windows::Win32::{
            Foundation::POINTL,
            System::{
                Com::{DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL},
                Ole::{CF_HDROP, DROPEFFECT_COPY, IDropTarget, OleInitialize, OleUninitialize, ReleaseStgMedium},
                SystemServices::MODIFIERKEYS_FLAGS,
            },
            UI::Shell::{BHID_SFUIObject, DragQueryFileW, HDROP},
        };
        use std::{ffi::OsString, os::windows::ffi::OsStringExt};

        let project = tempfile::tempdir()?;
        let explorer = tempfile::tempdir()?;
        let assets = project.path().join("assets");
        fs::create_dir(&assets)?;
        let mut p = Project::open(project.path().to_owned())?;
        let outgoing = assets.join("Из редактора.txt");
        let incoming = explorer.path().join("Из Проводника.txt");
        fs::write(&outgoing, "editor")?;
        fs::write(&incoming, "explorer")?;

        unsafe { OleInitialize(None)? };
        let result = (|| -> anyhow::Result<()> {
            unsafe {
                let source = windows::shell_file_data(&outgoing.canonicalize()?)?;
                let target: IDropTarget = windows::shell_file_item(explorer.path())?
                    .BindToHandler(None, &BHID_SFUIObject)?;
                let point = POINTL::default();
                let keys = MODIFIERKEYS_FLAGS(0);
                let mut effect = DROPEFFECT_COPY;
                target.DragEnter(&source, keys, point, &mut effect)?;
                anyhow::ensure!(effect == DROPEFFECT_COPY, "The Explorer target rejected copying");
                target.Drop(&source, keys, point, &mut effect)?;
                anyhow::ensure!(effect == DROPEFFECT_COPY, "The Explorer target did not copy the file");
                let dest = explorer.path().join(outgoing.file_name().unwrap());
                let started = Instant::now();
                while !dest.is_file() && started.elapsed() < Duration::from_secs(3) {
                    std::thread::sleep(Duration::from_millis(20));
                }
                assert_eq!(fs::read_to_string(dest)?, "editor");
                assert!(outgoing.is_file());

                let data = windows::shell_file_data(&incoming)?;
                let format = FORMATETC {
                    cfFormat: CF_HDROP.0,
                    ptd: std::ptr::null_mut(),
                    dwAspect: DVASPECT_CONTENT.0,
                    lindex: -1,
                    tymed: TYMED_HGLOBAL.0 as u32,
                };
                let mut medium = data.GetData(&format)?;
                let hdrop = HDROP(medium.u.hGlobal.0);
                let len = DragQueryFileW(hdrop, 0, None);
                let mut name = vec![0; len as usize + 1];
                let copied = DragQueryFileW(hdrop, 0, Some(&mut name));
                ReleaseStgMedium(&mut medium);
                let paths = [PathBuf::from(OsString::from_wide(&name[..copied as usize]))];
                let mut status = String::new();
                let imported = import_files(&mut p, &paths, Some(""), false, &mut status);
                assert!(status.is_empty(), "{status}");
                assert_eq!(imported.len(), 1);
                assert_eq!(fs::read_to_string(&imported[0].path)?, "explorer");
                assert!(incoming.is_file());
            }
            Ok(())
        })();
        unsafe { OleUninitialize() };
        result
    }

    #[test]
    fn file_transfers_preserve_names_and_place_lights() {
        let project = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        fs::create_dir_all(project.path().join("assets/demo")).unwrap();
        let mut p = Project::open(project.path().to_owned()).unwrap();
        let source = outside.path().join("Прожектор.light.json");
        fs::write(&source, r#"{"type":"light","position":[0,2,0]}"#).unwrap();
        let first = import_file(&p.root, &source, Some("demo"), false).unwrap();
        let second = import_file(&p.root, &source, Some("demo"), false).unwrap();
        let pasted = import_file(&p.root, &first.path, Some("demo"), true).unwrap();
        assert_eq!(second.id, "assets/demo/Прожектор (2).light.json");
        assert_eq!(pasted.id, "assets/demo/Прожектор (3).light.json");
        assert_eq!(fs::read(&first.path).unwrap(), fs::read(&source).unwrap());
        assert!(second.is_light());
        let op = second.scene_op(&p, None, Some(glam::Vec3::new(4., 0., 3.)), &mut String::new()).unwrap();
        assert_eq!(op["object"]["position"], json!([4., 2., 3.]));
        p.edit(&op).unwrap();

        p.edit(&json!({"op":"asset.move","file":first.asset(),"folder":""})).unwrap();
        assert!(p.root.join("assets/Прожектор.light.json").is_file());
        assert!(!first.path.exists());
        assert!(p.assets.is_empty());
        p.edit(&json!({"op":"undo"})).unwrap();
        assert!(first.path.is_file());
    }
}
