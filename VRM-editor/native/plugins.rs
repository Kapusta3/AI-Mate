use crate::project::{Object, Project, save};
use eframe::egui;
use serde_json::{Value, json};
use std::sync::LazyLock;
pub static BUILTINS: LazyLock<Value> =
    LazyLock::new(|| serde_json::from_str(include_str!("plugins.json")).unwrap());
#[derive(Clone)]
pub struct TrayState {
    pub effects: usize,
    pub mods: Vec<(String, String, bool)>,
}
pub fn tray_state(p: &Project) -> TrayState {
    TrayState {
        effects: (usize::from(active(p, "ps1")) << 7) | (usize::from(active(p, "vhs")) << 9),
        mods: p
            .definitions
            .as_object()
            .unwrap()
            .iter()
            .filter(|(_, d)| d["kind"] == "mod")
            .map(|(key, d)| {
                (
                    key.clone(),
                    d["name"].as_str().unwrap_or(key).to_owned(),
                    active(p, key),
                )
            })
            .collect(),
    }
}
pub fn active(p: &Project, name: &str) -> bool {
    if BUILTINS[name]["kind"] == "effect" {
        p.config["effects"]
            .as_array()
            .is_some_and(|s| s.iter().any(|e| e == name))
    } else {
        !p.config["disabledMods"]
            .as_array()
            .is_some_and(|mods| mods.iter().any(|entry| entry == name))
    }
}
pub fn vhs(p: &Project) -> Option<[f32; 5]> {
    let camera = p.scene.objects.iter().find(|o| o.kind == "camera")?;
    let values = params(p, camera, "vhs")?;
    let settings = ["strength", "bleed", "noise", "tracking", "tint"].map(|key| {
        values[key]
            .as_f64()
            .unwrap_or_else(|| BUILTINS["vhs"]["params"][key]["default"].as_f64().unwrap())
            .clamp(0., 1.) as f32
    });
    (settings[0] > 0.).then_some(settings)
}
pub fn normalize_ranges(def: &Value, values: &mut Value, edited: Option<&Value>) {
    if !values.is_object() {
        return;
    }
    for pair in def["orderedPairs"].as_array().into_iter().flatten() {
        let (Some(a), Some(b)) = (pair[0].as_str(), pair[1].as_str()) else {
            continue;
        };
        if values.get(a).is_none() && values.get(b).is_none() {
            continue;
        }
        let get = |key: &str| {
            let bounds = &def["params"][key];
            values[key]
                .as_f64()
                .or_else(|| bounds["default"].as_f64())
                .map(|v| {
                    v.max(bounds["min"].as_f64().unwrap_or(f64::MIN))
                        .min(bounds["max"].as_f64().unwrap_or(f64::MAX))
                })
        };
        let (Some(mut lo), Some(mut hi)) = (get(a), get(b)) else {
            continue;
        };
        if lo > hi {
            match edited.map(|e| (e[a].is_number(), e[b].is_number())) {
                Some((true, false)) => hi = lo,
                Some((false, true)) => lo = hi,
                _ => std::mem::swap(&mut lo, &mut hi),
            }
        }
        values[a] = json!(lo);
        values[b] = json!(hi);
    }
}
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Component {
    pub enabled: bool,
    pub params: Value,
}

fn configure_mod(definition: &mut Value, folder: &std::path::Path) -> anyhow::Result<()> {
    use anyhow::{Context, ensure};
    let path = folder.join("config.json");
    if !path.try_exists()? {
        return Ok(());
    }
    let mut config = crate::project::read(&path)?;
    let fields = config.as_object().context("Ожидается объект JSON")?;
    for (name, value) in fields {
        let spec = &definition["params"][name];
        if spec.is_null() {
            continue;
        }
        let valid = match spec["type"].as_str() {
            Some("animations") => value.as_array().is_some_and(|a| a.iter().all(Value::is_string)),
            Some("animation" | "string") => value.is_string(),
            Some("bool") => value.is_boolean(),
            Some("select") => spec["options"].as_array().is_some_and(|a| a.contains(value)),
            _ => value.as_f64().is_some_and(|v| {
                v >= spec["min"].as_f64().unwrap_or(f64::MIN)
                    && v <= spec["max"].as_f64().unwrap_or(f64::MAX)
            }),
        };
        ensure!(valid, "Некорректное значение {name}");
    }
    normalize_ranges(definition, &mut config, None);
    if let Some(params) = definition["params"].as_object_mut() {
        for (name, spec) in params {
            if let Some(value) = config.get(name) {
                spec["default"] = value.clone();
            }
        }
    }
    Ok(())
}

pub fn definitions(root: &std::path::Path) -> Value {
    definitions_with(root, &crate::extensions::manifests(root))
}

pub fn definitions_with(root: &std::path::Path, manifests: &std::collections::BTreeMap<String, Value>) -> Value {
    let mut definitions = BUILTINS.clone();
    for (name, manifest) in manifests {
        let mut definition = manifest["component"].clone();
        if !definition.is_object() {
            continue;
        }
        if let Err(error) = configure_mod(&mut definition, &root.join("mods").join(&name)) {
            definition["configError"] = json!(format!("config.json · {error}"));
        }
        let scene = manifest["scope"] == "scene";
        definition["kind"] = json!(if scene { "mod" } else { "component" });
        definition["frameMod"] = json!(
            manifest["command"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .any(|arg| std::path::Path::new(arg)
                    .file_name()
                    .is_some_and(|f| f == "frame.py"))
        );
        let key = if scene { name.clone() } else { format!("mod:{name}") };
        definitions[&key] = definition;
    }
    definitions
}

fn compatible(object: &Object, name: &str, definitions: &Value) -> bool {
    if BUILTINS[name].is_object() {
        return object.supports(name);
    }
    let definition = &definitions[name];
    if !definition.is_object() {
        return false;
    }
    match definition["target"].as_str().unwrap_or("vrm") {
        "vrm" => {
            object.kind == "model" && !object.file.as_deref().is_some_and(crate::avatar::is_obj)
        }
        "any" => true,
        kind => object.kind == kind,
    }
}

impl Object {
    pub fn supports(&self, name: &str) -> bool {
        match name {
            "pulse" => self.kind == "light",
            "rotation" => matches!(self.kind.as_str(), "group" | "model"),
            "ps1" | "vhs" => self.kind == "camera",
            _ => false,
        }
    }

    pub fn local_params(&self, name: &str) -> Option<&Value> {
        self.components
            .get(name)?
            .as_ref()
            .filter(|c| c.enabled)
            .map(|c| &c.params)
    }
}

fn defaults<'a>(p: &'a Project, name: &str) -> &'a Value {
    let map = if BUILTINS[name]["kind"] == "effect" {
        &p.scene.effects
    } else {
        &p.scene.mods
    };
    map.get(name).unwrap_or(&Value::Null)
}

pub fn params<'a>(p: &'a Project, object: &'a Object, name: &str) -> Option<&'a Value> {
    if !compatible(object, name, &p.definitions)
        || (p.definitions[name]["kind"] == "mod" && !active(p, name))
    {
        return None;
    }
    if object.components.contains_key(name) {
        return object.local_params(name);
    }
    (p.definitions[name]["kind"] != "component" && active(p, name)).then(|| defaults(p, name))
}

// The host reloads definitions every second. Send the effective defaults even
// to an already running mod, without copying them into scene.json.
fn frame_params(definition: &Value, overrides: &Value) -> Value {
    let mut values = if overrides.is_object() { overrides.clone() } else { json!({}) };
    if let Some(params) = definition["params"].as_object() {
        for (key, spec) in params {
            if values.get(key).is_none() && let Some(value) = spec.get("default") {
                values[key] = value.clone();
            }
        }
    }
    normalize_ranges(definition, &mut values, None);
    values
}

pub fn mod_frame_params(p: &Project, key: &str, overrides: &Value) -> Value {
    let def = &p.definitions[key];
    let mut values = frame_params(def, overrides);
    let folder = key.strip_prefix("mod:").unwrap_or(key);
    let prefix = format!("mods/{folder}/");
    let resolve = |value: &Value| {
        let path = value.as_str()?.replace('\\', "/");
        let relative = path.strip_prefix(&prefix).unwrap_or(&path);
        let full = format!("{prefix}{relative}");
        p.assets.contains_key(&full).then_some(Value::String(full))
    };
    if let Some(params) = def["params"].as_object() {
        for (name, spec) in params {
            match spec["type"].as_str() {
                Some("animation") => {
                    if values[name] != "" {
                        values[name] = resolve(&values[name]).or_else(|| resolve(&spec["default"]))
                            .unwrap_or_else(|| json!(""));
                    }
                }
                Some("animations") => {
                    let clips = values[name].as_array().into_iter().flatten().filter_map(resolve).collect();
                    values[name] = Value::Array(clips);
                }
                _ => {}
            }
        }
    }
    values
}

pub fn edit_component(object: &mut Object, req: &Value, definitions: &Value) -> anyhow::Result<()> {
    use anyhow::{Context, ensure};
    let name = req["name"].as_str().context("name")?;
    ensure!(
        compatible(object, name, definitions),
        "Компонент несовместим с объектом"
    );
    match req["action"].as_str() {
        Some("inherit") => {
            object.components.remove(name);
        }
        Some("remove") => {
            if definitions[name]["kind"] == "component" {
                object.components.remove(name);
            } else {
                // A missing override would immediately restore the scene component.
                object.components.insert(name.into(), None);
            }
        }
        Some("set") => {
            let mut component: Component = serde_json::from_value(req["component"].clone())?;
            ensure!(
                component.params.is_object(),
                "Ожидаются параметры компонента"
            );
            normalize_ranges(&definitions[name], &mut component.params, None);
            object.components.insert(name.into(), Some(component));
        }
        _ => anyhow::bail!("Неизвестная операция с компонентом"),
    }
    Ok(())
}

pub fn components(
    ui: &mut egui::Ui,
    p: &Project,
    object: &Object,
    clipboard: &mut Option<(String, Component)>,
    op: &mut Option<Value>,
) {
    ui.add_space(10.);
    ui.heading("Компоненты");
    ui.add_space(3.);
    let mut available = Vec::new();
    for (name, definition) in p.definitions.as_object().unwrap() {
        if !compatible(object, name, &p.definitions) {
            continue;
        }
        let label = definition["name"].as_str().unwrap_or(name);
        let local = object.components.get(name);
        let inherited = definition["kind"] != "component";
        let initial = || Component {
            enabled: inherited && active(p, name),
            params: defaults(p, name)
                .as_object()
                .cloned()
                .map(Value::Object)
                .unwrap_or_else(|| json!({})),
        };
        let mut component = match local {
            Some(Some(value)) => value.clone(),
            None if inherited => initial(),
            _ => {
                available.push((name, label, inherited));
                continue;
            }
        };
        ui.push_id(name, |ui| {
            let mut changed = false;
            let mut remove = false;
            let id = ui.make_persistent_id("expanded");
            let mut open = ui.data(|data| data.get_temp::<bool>(id)).unwrap_or(local.is_some());
            crate::editor::section_frame().show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.spacing_mut().item_spacing = egui::vec2(4., 6.);
                ui.horizontal(|ui| {
                    changed = ui.checkbox(&mut component.enabled, "").on_hover_text("Включить компонент").changed();
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        remove = ui.add_sized([22., 22.], egui::Button::new(
                            egui::RichText::new("×").size(17.).color(egui::Color32::from_rgb(240, 160, 151))
                        ).frame(false)).on_hover_text("Удалить компонент с объекта").clicked();
                        ui.menu_button("…", |ui| {
                            if local.is_none() && ui.button("Сделать локальным").clicked() {
                                changed = true;
                                ui.close_menu();
                            }
                            if ui.button("Копировать").clicked() {
                                *clipboard = Some((name.clone(), component.clone()));
                                ui.close_menu();
                            }
                            if inherited && local.is_some() && ui.button("Как в сцене").clicked() {
                                *op = Some(json!({"op":"component","action":"inherit","id":object.id,"name":name}));
                                ui.close_menu();
                            }
                            if local.is_some() && definition["frameMod"] == true
                                && ui.button("Сбросить к config.json").clicked()
                            {
                                component.params = json!({});
                                changed = true;
                                ui.close_menu();
                            }
                            if ui.button("Удалить").clicked() {
                                remove = true;
                                ui.close_menu();
                            }
                        });
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            let arrow = if open { "−" } else { "+" };
                            let title = egui::RichText::new(format!("{arrow}  {label}")).strong();
                            if ui.add(egui::Label::new(title).truncate().sense(egui::Sense::click()))
                                .on_hover_text(label).clicked() {
                                open = !open;
                                ui.data_mut(|data| data.insert_temp(id, open));
                            }
                        });
                    });
                });
                if open {
                    ui.separator();
                    if inherited {
                        let source = if local.is_none() { "Настройки сцены" } else { "Настройки объекта" };
                        ui.label(egui::RichText::new(source).small().color(crate::editor::MUTED));
                    }
                    ui.spacing_mut().slider_width = (ui.available_width() - 65.).max(60.);
                    if let Some(patch) = parameters(ui, p, name, Some(&component.params)) {
                        for (key, value) in patch.as_object().unwrap() {
                            component.params[key] = value.clone();
                        }
                        changed = true;
                    }
                }
            });
            if remove {
                ui.data_mut(|data| data.remove::<bool>(id));
                *op = Some(json!({"op":"component","action":"remove","id":object.id,"name":name}));
            } else if changed {
                *op = Some(json!({"op":"component","action":"set","id":object.id,"name":name,"component":component}));
            }
            ui.add_space(3.);
        });
    }
    if !available.is_empty() {
        ui.menu_button("+ Добавить компонент", |ui| {
            for (name, label, inherited) in available {
                if ui.button(label).clicked() {
                    let values = defaults(p, name).as_object().cloned().unwrap_or_default();
                    *op = Some(
                        json!({"op":"component","action":"set","id":object.id,"name":name,
                        "component":{"enabled":true,"params":values}}),
                    );
                    ui.close_menu();
                }
                if inherited && ui.small_button(format!("Как в сцене · {label}")).clicked()
                {
                    *op = Some(
                        json!({"op":"component","action":"inherit","id":object.id,"name":name}),
                    );
                    ui.close_menu();
                }
            }
        });
    }
    if let Some((name, value)) = clipboard.as_ref()
        && compatible(object, name, &p.definitions)
        && ui
            .button(format!(
                "Вставить · {}",
                p.definitions[name]["name"].as_str().unwrap_or(name)
            ))
            .clicked()
    {
        *op = Some(
            json!({"op":"component","action":"set","id":object.id,"name":name,"component":value}),
        );
    }
}

pub fn selector(
    ui: &mut egui::Ui,
    p: &mut Project,
    kind: &str,
    selected: &mut Option<String>,
    status: &mut String,
) {
    let definitions = p.definitions.clone();
    for (name, definition) in definitions
        .as_object()
        .unwrap()
        .iter()
        .filter(|(_, definition)| definition["kind"] == kind)
    {
        ui.push_id(name, |ui| {
            ui.horizontal(|ui| {
                toggle_control(ui, p, name, status, "");
                if ui
                    .selectable_label(
                        selected.as_ref() == Some(name),
                        definition["name"].as_str().unwrap_or(name),
                    )
                    .clicked()
                {
                    *selected = Some(name.clone());
                    ui.close_menu();
                }
            });
        });
    }
}
pub fn toggle_control(
    ui: &mut egui::Ui,
    p: &mut Project,
    name: &str,
    status: &mut String,
    label: &str,
) {
    let mut enabled = active(p, name);
    if ui.checkbox(&mut enabled, label).changed()
        && let Err(error) = toggle(p, name)
    {
        *status = error.to_string();
    }
}
pub fn toggle(p: &mut Project, name: &str) -> anyhow::Result<()> {
    let effect = BUILTINS[name]["kind"] == "effect";
    let key = if effect { "effects" } else { "disabledMods" };
    let mut config = p.config.clone();
    let mut list = config[key].as_array().cloned().unwrap_or_default();
    if list.iter().any(|v| v == name) {
        list.retain(|v| v != name);
    } else {
        list.push(json!(name));
    }
    config[key] = json!(list);
    save(&p.root.join("config.json"), &config)?;
    p.config = config;
    Ok(())
}
pub fn inspector(ui: &mut egui::Ui, p: &Project, name: &str) -> Option<Value> {
    let d = &p.definitions[name];
    ui.heading(d["name"].as_str().unwrap_or(name));
    if d["kind"] == "mod" {
        ui.label(egui::RichText::new(format!("mods/{name}/config.json")).small().color(crate::editor::MUTED));
        if defaults(p, name).as_object().is_some_and(|v| !v.is_empty())
            && ui.button("Сбросить к config.json").clicked()
        {
            return Some(json!({"op":"mod","name":name,"reset":true,"patch":{}}));
        }
    }
    parameters(ui, p, name, Some(defaults(p, name)))
        .map(|patch| json!({"op":d["kind"],"name":name,"patch":patch}))
}

fn mod_animations<'a>(p: &'a Project, name: &str) -> impl Iterator<Item = &'a String> {
    let folder = name.strip_prefix("mod:").unwrap_or(name);
    let prefix = format!("mods/{folder}/");
    p.assets.keys().filter(move |key| key.starts_with(&prefix))
}

fn parameters(
    ui: &mut egui::Ui,
    p: &Project,
    name: &str,
    existing: Option<&Value>,
) -> Option<Value> {
    let d = &p.definitions[name];
    let mut patch = json!({});
    if let Some(error) = d["configError"].as_str() {
        ui.colored_label(egui::Color32::LIGHT_RED, error);
    }
    if let Some(params) = d["params"].as_object() {
        for (k, def) in params {
            let mut v = existing
                .and_then(|m| m.get(k))
                .unwrap_or(&def["default"])
                .clone();
            let before = v.clone();
            ui.push_id(k, |ui| {
                let label = def["label"].as_str().unwrap_or(k);
                match def["type"].as_str() {
                    Some("string") => {
                        ui.label(label);
                        let mut text = v.as_str().unwrap_or_default().to_owned();
                        if ui.text_edit_singleline(&mut text).changed() {
                            v = json!(text);
                        }
                    }
                    Some("bool") => {
                        let mut b = v.as_bool().unwrap_or(false);
                        if ui.checkbox(&mut b, label).changed() {
                            v = json!(b);
                        }
                    }
                    Some("select") | Some("animation") => {
                        ui.label(label);
                        egui::ComboBox::from_id_salt(k)
                            .selected_text(v.as_str().unwrap_or("—"))
                            .show_ui(ui, |ui| {
                                if def["type"] == "select" {
                                    for item in def["options"].as_array().into_iter().flatten() {
                                        ui.selectable_value(
                                            &mut v,
                                            item.clone(),
                                            item.as_str().unwrap_or(""),
                                        );
                                    }
                                } else {
                                    ui.selectable_value(&mut v, json!(""), "—");
                                    for f in mod_animations(p, name) {
                                        let base = f.rsplit('/').next().unwrap_or(f);
                                        if ui.selectable_label(v == f.as_str() || v == base, base).clicked() {
                                            v = json!(f);
                                        }
                                    }
                                }
                            });
                    }
                    Some("animations") => {
                        ui.collapsing(label, |ui| {
                            let mut list = v.as_array().cloned().unwrap_or_default();
                            for f in mod_animations(p, name) {
                                let base = f.rsplit('/').next().unwrap_or(f);
                                let mut on = list.iter().any(|x| x == f || x == base);
                                if ui.checkbox(&mut on, base).changed() {
                                    list.retain(|x| x != f && x != base);
                                    if on {
                                        list.push(json!(f));
                                    }
                                    v = json!(list);
                                }
                            }
                        });
                    }
                    _ => {
                        let mut n = v.as_f64().unwrap_or(0.);
                        ui.label(label);
                        if ui
                            .add(
                                egui::Slider::new(
                                    &mut n,
                                    def["min"].as_f64().unwrap_or(0.)
                                        ..=def["max"].as_f64().unwrap_or(1.),
                                )
                                .step_by(def["step"].as_f64().filter(|v| *v > 0.).unwrap_or(0.01)),
                            )
                            .changed()
                        {
                            v = json!(n);
                        }
                    }
                }
            });
            if before != v {
                patch[k] = v;
            }
        }
    }
    patch
        .as_object()
        .is_some_and(|m| !m.is_empty())
        .then_some(patch)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mod_config_reloads_and_respects_overrides() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("config.json");
        let schema = json!({"params":{
            "clips":{"type":"animations","default":["old.anim"]},
            "speed":{"min":0,"max":5,"default":1}
        }});
        for speed in [2, 4] {
            save(&file, &json!({"clips":["new.fbx"],"speed":speed})).unwrap();
            let mut def = schema.clone();
            configure_mod(&mut def, dir.path()).unwrap();
            assert_eq!(frame_params(&def, &Value::Null)["speed"], speed);
            assert_eq!(frame_params(&def, &json!({"speed":3})), json!({"speed":3,"clips":["new.fbx"]}));
        }
        save(&file, &json!({"clips":[false]})).unwrap();
        let mut def = schema.clone();
        assert!(configure_mod(&mut def, dir.path()).is_err());
        assert_eq!(def, schema);
    }

    #[test]
    fn animation_choices_stay_inside_the_mod() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("assets")).unwrap();
        let mut p = Project::open(dir.path().to_owned()).unwrap();
        for key in ["animations/Idle.fbx", "mods/wave/Idle.fbx", "mods/wave/sub/a.anim",
                    "mods/wave-extra/Idle.fbx", "mods/other/Idle.fbx"] {
            p.assets.insert(key.into(), dir.path().join(key));
        }
        for name in ["wave", "mod:wave"] {
            assert_eq!(mod_animations(&p, name).map(String::as_str).collect::<Vec<_>>(),
                       ["mods/wave/Idle.fbx", "mods/wave/sub/a.anim"]);
        }
        assert_eq!(mod_animations(&p, "missing").count(), 0);
    }

    #[test]
    fn old_ranges_and_individual_endpoint_updates_remain_ordered() {
        let def = json!({"orderedPairs":[["low","high"]]});
        let mut settings = json!({"low":30,"high":12});
        normalize_ranges(&def, &mut settings, None);
        assert_eq!(settings, json!({"low":12.0,"high":30.0}));
        for (changes, expected) in [
            (json!({"low":80}), [80., 80.]),
            (json!({"high":15}), [15., 15.]),
        ] {
            for (key, value) in changes.as_object().unwrap() {
                settings[key] = value.clone();
            }
            normalize_ranges(&def, &mut settings, Some(&changes));
            assert_eq!(
                [
                    settings["low"].as_f64().unwrap(),
                    settings["high"].as_f64().unwrap()
                ],
                expected
            );
        }
    }
}
