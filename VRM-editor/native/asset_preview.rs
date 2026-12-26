use crate::{
    animation,
    avatar::{self, Avatar},
    editor,
    preview_player::{Model, Player},
    render::Renderer,
};
use anyhow::{Context, Result};
use eframe::egui::{self, Color32, RichText, Vec2};
use serde_json::Value;
use std::{
    collections::HashMap,
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc},
    thread,
    time::SystemTime,
};

enum Content {
    Model(Model),
    Image(image::RgbaImage),
    Text(String, bool),
    File,
}
#[derive(Clone, PartialEq, Eq)]
struct Key {
    path: PathBuf,
    rig: Option<PathBuf>,
    modified: Option<SystemTime>,
}
struct Job {
    request: u64,
    key: Key,
    config: Value,
    ctx: egui::Context,
}
pub struct AssetPreview {
    root_editor: RootEditor,
    ground: Option<crate::ground::Mode>,
    ground_error: String,
    reload: bool,
    key: Option<Key>,
    serial: u64,
    jobs: mpsc::Sender<Job>,
    ready: mpsc::Receiver<(u64, Result<Content>)>,
    content: Option<Result<Content>>,
    texture: Option<egui::TextureHandle>,
    player: Player,
}
impl Default for AssetPreview {
    fn default() -> Self {
        let (jobs, pending) = mpsc::channel::<Job>();
        let (complete, ready) = mpsc::channel();
        thread::spawn(move || {
            let mut avatars = HashMap::<PathBuf, (Option<SystemTime>, Arc<Avatar>)>::new();
            while let Ok(mut job) = pending.recv() {
                if let Some(newest) = pending.try_iter().last() {
                    job = newest;
                }
                let content = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    load(&job.key, &job.config, &mut avatars)
                }))
                .unwrap_or_else(|_| Err(anyhow::anyhow!("Повреждённые данные файла")));
                if complete.send((job.request, content)).is_err() {
                    break;
                }
                job.ctx.request_repaint();
            }
        });
        Self {
            key: None,
            root_editor: RootEditor::default(),
            ground: None,
            ground_error: String::new(),
            reload: false,
            serial: 0,
            jobs,
            ready,
            content: None,
            texture: None,
            player: Player::default(),
        }
    }
}
fn load(
    key: &Key,
    config: &Value,
    avatars: &mut HashMap<PathBuf, (Option<SystemTime>, Arc<Avatar>)>,
) -> Result<Content> {
    let ext = key
        .path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let is_model = avatar::is_model(&key.path);
    if is_model || matches!(ext.as_str(), "fbx" | "anim" | "unitymotion") {
        let path = if is_model {
            &key.path
        } else {
            key.rig
                .as_ref()
                .context("Выберите VRM-модель для предпросмотра анимации")?
        };
        let modified = if is_model {
            key.modified
        } else {
            fs::metadata(path).and_then(|m| m.modified()).ok()
        };
        let avatar =
            if let Some((_, value)) = avatars.get(path).filter(|(cached, _)| *cached == modified) {
                value.clone()
            } else {
                let value = avatar::load(path)?;
                if avatars.len() >= 8 {
                    avatars.clear();
                }
                avatars.insert(path.clone(), (modified, value.clone()));
                value
            };
        let clip = if is_model {
            None
        } else {
            Some(animation::load(&key.path, &avatar.rig, config)?)
        };
        return Ok(Content::Model(Model::new(avatar, clip)));
    }
    if matches!(ext.as_str(), "png" | "jpg" | "jpeg") {
        let image = image::ImageReader::open(&key.path)?
            .decode()?
            .thumbnail(720, 480)
            .into_rgba8();
        return Ok(Content::Image(image));
    }
    let file = fs::File::open(&key.path)?;
    let mut bytes = Vec::new();
    file.take(48 * 1024 + 4).read_to_end(&mut bytes)?;
    let truncated = bytes.len() > 48 * 1024;
    if truncated {
        bytes.truncate(48 * 1024);
    }
    if let Some(text) = text_sample(&bytes, truncated) {
        return Ok(Content::Text(text, truncated));
    }
    Ok(crate::windows::thumbnail(&key.path).map_or(Content::File, Content::Image))
}
fn text_sample(bytes: &[u8], truncated: bool) -> Option<String> {
    if bytes.starts_with(&[0xff, 0xfe]) || bytes.starts_with(&[0xfe, 0xff]) {
        let from_bytes = if bytes[0] == 0xff {
            u16::from_le_bytes
        } else {
            u16::from_be_bytes
        };
        return Some(String::from_utf16_lossy(
            &bytes[2..]
                .chunks_exact(2)
                .map(|p| from_bytes([p[0], p[1]]))
                .collect::<Vec<_>>(),
        ));
    }
    if bytes
        .iter()
        .any(|b| *b < 32 && !matches!(b, b'\t' | b'\r' | b'\n' | 0x0c))
    {
        return None;
    }
    let text = match std::str::from_utf8(bytes) {
        Ok(text) => text,
        Err(e) if truncated && e.error_len().is_none() => {
            std::str::from_utf8(&bytes[..e.valid_up_to()]).ok()?
        }
        _ => return None,
    };
    Some(text.trim_start_matches('\u{feff}').to_owned())
}
impl AssetPreview {
    pub fn animation_inspector(&mut self, ui: &mut egui::Ui, path: &Path) {
        use crate::ground::Mode;
        if self.key.as_ref().is_none_or(|key| key.path != path) {
            ui.ctx().request_repaint();
            return;
        }
        ui.add(egui::Label::new(path.file_name().unwrap_or_default().to_string_lossy()).truncate());
        if self.ground.is_none() {
            self.ground = Some(Mode::load(path).unwrap_or_else(|e| {
                self.ground_error = e.to_string();
                Mode::Auto
            }));
        }
        editor::section_frame().show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.strong("Контакт стоп с землёй");
            let choices = [
                (Mode::Auto, "Автоматически", "Сохраняет отрыв от пола при прыжках."),
                (Mode::Plant, "Фиксация обеих стоп", "Для стойки и жестов на месте."),
                (Mode::Step, "Шаги", "Поддерживает опорную стопу на уровне пола."),
                (Mode::Off, "Без коррекции", "Оставляет исходное движение ног."),
            ];
            let current = self.ground.unwrap();
            let mut selected = current;
            let (_, label, hint) = choices.iter().find(|c| c.0 == current).unwrap();
            egui::ComboBox::from_id_salt("ground_mode")
                .width(ui.available_width())
                .selected_text(*label)
                .show_ui(ui, |ui| {
                    for (mode, title, description) in choices {
                        ui.selectable_value(&mut selected, mode, title).on_hover_text(description);
                    }
                });
            if selected != current {
                match selected.save(path) {
                    Ok(()) => {
                        self.ground = Some(selected);
                        self.ground_error.clear();
                        crate::root_motion::REVISION.fetch_add(1, std::sync::atomic::Ordering::Release);
                        self.reload = true;
                        ui.ctx().request_repaint();
                    }
                    Err(e) => self.ground_error = e.to_string(),
                }
            }
            ui.label(RichText::new(*hint).small().color(editor::MUTED));
            if !self.ground_error.is_empty() {
                ui.colored_label(Color32::LIGHT_RED, format!("ground.json · {}", self.ground_error));
            }
        });
        ui.add_space(5.);
        ui.heading("Root Motion");
        if path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("unitymotion")) {
            ui.label("Root Transform рассчитан в Unity");
            return;
        }
        let preset = match &self.content {
            Some(Ok(Content::Model(model))) => model.clip.as_ref().and_then(|clip| clip.preset),
            _ => None,
        };
        if self.content.is_none() && path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("anim")) {
            ui.spinner();
            return;
        }
        if self.root_editor.show(ui, path, preset) {
            self.reload = true;
            ui.ctx().request_repaint();
        }
    }

    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        path: Option<&Path>,
        modified: Option<SystemTime>,
        rig: Option<&Path>,
        renderer: Arc<Mutex<Renderer>>,
        config: &Value,
    ) {
        let key = path.map(|path| Key {
            path: path.to_owned(),
            rig: rig.map(Path::to_owned),
            modified,
        });
        let changed = self.key != key;
        if changed {
            self.root_editor = RootEditor::default();
            self.ground = None;
            self.ground_error.clear();
            self.key = key;
            self.player.select(self.key.as_ref().is_some_and(|key| key.rig.is_some()));
        }
        if changed || self.reload {
            self.player.invalidate_pose();
            self.reload = false;
            self.serial = self.serial.wrapping_add(1);
            self.content = None;
            self.texture = None;
            if let Some(key) = self.key.clone() {
                let _ = self.jobs.send(Job {
                    request: self.serial,
                    key,
                    config: config.clone(),
                    ctx: ui.ctx().clone(),
                });
            }
        }
        for (request, data) in self.ready.try_iter() {
            if request == self.serial {
                self.content = Some(data);
            }
        }
        let Some(key) = &self.key else {
            ui.label(RichText::new("Выберите файл").color(editor::MUTED));
            return;
        };
        let name = key.path.file_name().unwrap_or_default().to_string_lossy();
        if !matches!(self.content, Some(Ok(Content::Model(_)))) {
            ui.add(egui::Label::new(name.as_ref()).truncate());
        }
        match self.content.as_ref() {
            Some(Ok(Content::Model(model))) => self.player.show(ui, model, &name, renderer),
            Some(Ok(Content::Image(rgba))) => {
                let texture = self.texture.get_or_insert_with(|| {
                    ui.ctx().load_texture(
                        "asset-preview",
                        egui::ColorImage::from_rgba_unmultiplied(
                            [rgba.width() as usize, rgba.height() as usize],
                            rgba.as_raw(),
                        ),
                        egui::TextureOptions::LINEAR,
                    )
                });
                ui.add(
                    egui::Image::from_texture(&*texture)
                        .max_size(ui.available_size().max(Vec2::splat(1.))),
                );
            }
            Some(Ok(Content::Text(text, truncated))) => {
                if *truncated {
                    ui.label(RichText::new("Начало файла").color(editor::MUTED));
                }
                egui::ScrollArea::both()
                    .id_salt("asset_text")
                    .show(ui, |ui| {
                        ui.add(
                            egui::Label::new(RichText::new(text).monospace().size(11.))
                                .selectable(true)
                                .wrap(),
                        );
                    });
            }
            Some(Ok(Content::File)) => {
                let ext = key
                    .path
                    .extension()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_uppercase();
                ui.label(
                    RichText::new(if ext.is_empty() {
                        String::from("Файл")
                    } else {
                        ext
                    })
                    .color(Color32::LIGHT_GRAY),
                );
                if let Ok(meta) = fs::metadata(&key.path) {
                    ui.label(format!("{:.1} КБ", meta.len() as f64 / 1024.));
                }
                if ui.button("Открыть файл").clicked() {
                    crate::windows::open_file(&key.path, false);
                }
            }
            Some(Err(error)) => {
                ui.label(RichText::new(error.to_string()).color(editor::MUTED));
            }
            None => {
                ui.spinner();
            }
        }
    }
}
#[cfg(test)]
mod tests {
    #[test]
    fn text_preview_accepts_utf16_and_rejects_binary() {
        assert_eq!(
            super::text_sample(&[0xff, 0xfe, b'A', 0], false).as_deref(),
            Some("A")
        );
        assert!(super::text_sample(&[0x01, 0x04, 0x00], false).is_none());
    }
}

#[derive(Default)]
struct RootEditor {
    initialized: bool,
    enabled: bool,
    options: crate::root_motion::Options,
    error: String,
}
impl RootEditor {
    fn show(
        &mut self,
        ui: &mut egui::Ui,
        path: &Path,
        preset: Option<crate::root_motion::Options>,
    ) -> bool {
        use crate::root_motion::{self, Height};
        let file = root_motion::file(path);
        if !self.initialized {
            self.initialized = true;
            self.error.clear();
            let saved: Option<root_motion::Options> = fs::read(&file)
                .ok()
                .and_then(|bytes| serde_json::from_slice(&bytes).ok())
                .flatten();
            self.enabled = saved.is_some();
            self.options = saved.or(preset).unwrap_or_default();
        }
        let mut applied = false;
        ui.vertical(|ui| {
            ui.checkbox(&mut self.enabled,"Использовать настройки клипа").on_hover_text("Если выключено, Root Motion рассчитывается автоматически. Контакт стоп настраивается отдельно.");
            if let Some(preset)=preset {
                if ui.button("Загрузить из .anim").clicked(){self.enabled=true; self.options=preset;}
            }
            ui.add_enabled_ui(self.enabled,|ui|{
                let o=&mut self.options;
                ui.checkbox(&mut o.loop_pose,"Loop Pose");
                ui.separator();
                ui.strong("Root Transform Rotation");
                ui.push_id("rotation",|ui|{
                    ui.checkbox(&mut o.bake_rotation,"Bake Into Pose");
                    egui::ComboBox::from_label("Based Upon").selected_text(if o.original_rotation {"Original"}else{"Body Orientation"}).show_ui(ui,|ui|{
                        ui.selectable_value(&mut o.original_rotation,true,"Original");
                        ui.selectable_value(&mut o.original_rotation,false,"Body Orientation");
                    });
                    ui.add(egui::DragValue::new(&mut o.angle).speed(0.5).prefix("Offset  ").suffix("°"));
                });
                ui.separator();
                ui.strong("Root Transform Position (Y)");
                ui.push_id("height",|ui|{
                    ui.checkbox(&mut o.bake_y,"Bake Into Pose");
                    let choices=[(Height::Original,"Original"),(Height::Center,"Center of Mass"),(Height::Feet,"Feet")];
                    egui::ComboBox::from_label("Based Upon").selected_text(choices.iter().find(|c|c.0==o.height).unwrap().1).show_ui(ui,|ui|{
                        for (value,label) in choices {ui.selectable_value(&mut o.height,value,label);}
                    });
                    ui.add(egui::DragValue::new(&mut o.offset).speed(0.001).prefix("Offset  ").suffix(" м"));
                });
                ui.separator();
                ui.strong("Root Transform Position (XZ)");
                ui.push_id("xz",|ui|{
                    ui.checkbox(&mut o.bake_xz,"Bake Into Pose");
                    egui::ComboBox::from_label("Based Upon").selected_text(if o.original_xz {"Original"}else{"Center of Mass"}).show_ui(ui,|ui|{
                        ui.selectable_value(&mut o.original_xz,true,"Original");
                        ui.selectable_value(&mut o.original_xz,false,"Center of Mass");
                    });
                });
            });
            ui.separator();
            ui.label("Без Bake Into Pose движение передаётся объекту,\nесли у модели включён Apply Root Motion.");
            if ui.button("Применить").clicked(){
                match crate::project::save(&file,&self.enabled.then_some(self.options)){
                    Ok(())=>{root_motion::REVISION.fetch_add(1,std::sync::atomic::Ordering::Release);applied=true;}
                    Err(e)=>self.error=e.to_string(),
                }
            }
            if !self.error.is_empty(){ui.colored_label(Color32::RED,&self.error);}
        });
        applied
    }
}
