use anyhow::{Context, Result, bail, ensure};
use glam::{EulerRot, Mat3, Mat4, Quat};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    fs,
    io::Write,
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

fn unit() -> [f32; 3] {
    [1.; 3]
}
fn yes() -> bool {
    true
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Object {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub parent: Option<String>,
    #[serde(default = "yes")]
    pub visible: bool,
    #[serde(default)]
    pub position: [f32; 3],
    #[serde(default)]
    pub rotation: [f32; 3],
    #[serde(default = "unit")]
    pub scale: [f32; 3],
    #[serde(default)]
    pub file: Option<String>,
    #[serde(default)]
    pub animation: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub components: BTreeMap<String, Option<crate::plugins::Component>>,
    #[serde(flatten)]
    pub fields: BTreeMap<String, Value>,
}
impl Object {
    pub fn light_color(&self) -> [f32; 3] {
        self.fields
            .get("color")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or([1.; 3])
    }

    pub fn is_point_light(&self) -> bool {
        self.fields.get("lightType").and_then(Value::as_str) == Some("point")
    }

    pub fn light_cone(&self, world: Mat4) -> Option<LightCone> {
        if self.is_point_light() {
            return None;
        }
        let basis = Mat3::from_mat4(world);
        let determinant = basis.determinant();
        if !determinant.is_finite() || determinant == 0. {
            return None;
        }
        let inverse = basis.inverse();
        if !inverse.is_finite() {
            return None;
        }
        Some(LightCone {
            basis,
            inverse,
            range: self.number("range", DEFAULT_LIGHT_RANGE),
            half_angle: self.number("coneAngle", DEFAULT_CONE_ANGLE).to_radians() * 0.5,
        })
    }

    fn patched(&self, patch: &Value) -> Result<Self> {
        let mut v = serde_json::to_value(self)?;
        for (k, val) in patch.as_object().context("patch")? {
            ensure!(!matches!(k.as_str(), "id" | "parent" | "type"), "Поле защищено");
            v[k] = val.clone();
        }
        Ok(serde_json::from_value(v)?)
    }

    pub fn matrix(&self) -> Mat4 {
        let [x, y, z] = self.rotation.map(f32::to_radians);
        Mat4::from_scale_rotation_translation(
            self.scale.into(),
            Quat::from_euler(EulerRot::XYZ, x, y, z),
            self.position.into(),
        )
    }
    pub fn number(&self, k: &str, d: f32) -> f32 {
        self.fields
            .get(k)
            .and_then(Value::as_f64)
            .map_or(d, |x| x as f32)
    }
}
pub const MAX_LIGHTS: usize = 32;
pub const DEFAULT_LIGHT_RANGE: f32 = 5.;
pub const DEFAULT_CONE_ANGLE: f32 = 45.;
pub const CONE_ANGLE_RANGE: std::ops::RangeInclusive<f32> = 1. ..=170.;

pub struct LightCone {
    pub basis: Mat3,
    pub inverse: Mat3,
    pub range: f32,
    pub half_angle: f32,
}

impl LightCone {
    pub fn depth(&self) -> f32 {
        self.range * self.basis.z_axis.length()
    }

    pub fn radii(&self) -> [glam::Vec3; 2] {
        let radius = self.range * self.half_angle.tan();
        [self.basis.x_axis * radius, self.basis.y_axis * radius]
    }

    pub fn scaled_angle(&self, degrees: f32) -> f32 {
        let ratio = self.basis.x_axis.length() / self.basis.z_axis.length();
        2. * ((degrees.to_radians() * 0.5).tan() * ratio).atan().to_degrees()
    }

    pub fn local_angle(&self, degrees: f32) -> f32 {
        let ratio = self.basis.z_axis.length() / self.basis.x_axis.length();
        2. * ((degrees.to_radians() * 0.5).tan() * ratio).atan().to_degrees()
    }
}

pub struct Light {
    pub position_range: [f32; 4],
    pub cone_rows: [[f32; 4]; 3],
    pub color_intensity: [f32; 4],
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Scene {
    #[serde(skip)]
    pub root_motion: HashMap<String,crate::root_motion::Delta>,
    #[serde(skip)]
    phases: HashMap<String, f32>,
    pub version: u32,
    pub objects: Vec<Object>,
    #[serde(default)]
    pub mods: BTreeMap<String, Value>,
    #[serde(default)]
    pub effects: BTreeMap<String, Value>,
    #[serde(flatten)]
    extra: BTreeMap<String, Value>,
}
impl Scene {
    pub fn advance_components(&mut self, dt: f32) {
        for object in &self.objects {
            let rate = if object.kind == "light" {
                object.local_params("pulse").map(|params| {
                    let hz = params["frequency"].as_f64().unwrap_or(1.).clamp(0.1, 10.);
                    hz as f32 * std::f32::consts::TAU
                })
            } else if matches!(object.kind.as_str(), "group" | "model") {
                object.local_params("rotation").map(|params| {
                    (params["speed"].as_f64().unwrap_or(30.).clamp(-360., 360.) as f32).to_radians()
                })
            } else {
                None
            };
            if let Some(rate) = rate {
                let phase = self.phases.entry(object.id.clone()).or_default();
                *phase = (*phase + dt * rate).rem_euclid(std::f32::consts::TAU);
            } else {
                self.phases.remove(&object.id);
            }
        }
    }

    fn local_matrix(&self, object: &Object) -> Mat4 {
        let mut matrix = object.matrix();
        if object.kind != "light"
            && let Some(angle) = self.phases.get(&object.id)
        {
            matrix *= Mat4::from_rotation_y(*angle);
        }
        if object.fields.get("applyRootMotion")==Some(&Value::Bool(true))
            && let Some(delta)=self.root_motion.get(&object.id) {
            matrix*=Mat4::from_rotation_translation(delta.q,delta.p);
        }
        matrix
    }

    fn lights(&self, preview: Option<&Object>) -> Option<Vec<Light>> {
        let objects = self.objects.iter().filter(|o| o.kind == "light");
        if self.extra.get("sceneLighting") != Some(&Value::Bool(true))
            && objects.clone().next().is_none()
        {
            return None;
        }
        Some(
            objects
                .filter_map(|o| {
                    let o = preview.filter(|p| p.id == o.id).unwrap_or(o);
                    let (world, visible) = self.world_preview(o, preview);
                    if !visible {
                        return None;
                    }
                    let (range, cone_rows) = if o.is_point_light() {
                        (o.number("range", DEFAULT_LIGHT_RANGE), [[0.; 4]; 3])
                    } else {
                        let cone = o.light_cone(world)?;
                        let cutoff = [cone.half_angle.cos(), 0., 0.];
                        let rows = std::array::from_fn(|i| {
                            cone.inverse.row(i).extend(cutoff[i]).to_array()
                        });
                        (cone.range, rows)
                    };
                    let [r, g, b] = o.light_color();
                    let mut intensity = o.number("intensity", 1.);
                    if let Some(params) = o.local_params("pulse") {
                        let phase = self.phases.get(&o.id).copied().unwrap_or_default();
                        let depth = params["depth"].as_f64().unwrap_or(0.5).clamp(0., 1.) as f32;
                        intensity *= 1. - depth * (phase * 0.5).sin().powi(2);
                    }
                    Some(Light {
                        position_range: world.w_axis.truncate().extend(range).to_array(),
                        cone_rows,
                        color_intensity: [r, g, b, intensity],
                    })
                })
                .collect(),
        )
    }

    pub fn get(&self, id: &str) -> Result<&Object> {
        self.objects
            .iter()
            .find(|x| x.id == id)
            .context("Объект не найден")
    }
    pub fn world(&self, o: &Object) -> (Mat4, bool) {
        self.world_preview(o, None)
    }

    pub fn world_preview(&self, o: &Object, preview: Option<&Object>) -> (Mat4, bool) {
        let mut m = self.local_matrix(o);
        let mut visible = o.visible;
        let mut p = o.parent.as_deref();
        while let Some(parent) = p.and_then(|id| self.get(id).ok()) {
            let parent = preview.filter(|p| p.id == parent.id).unwrap_or(parent);
            m = self.local_matrix(parent) * m;
            visible &= parent.visible;
            p = parent.parent.as_deref();
        }
        (m, visible)
    }
    pub fn worlds(&self) -> HashMap<&str, (Mat4, bool)> {
        let mut children = HashMap::<Option<&str>, Vec<&Object>>::new();
        for object in &self.objects {
            children
                .entry(object.parent.as_deref())
                .or_default()
                .push(object);
        }
        let mut result = HashMap::with_capacity(self.objects.len());
        let mut queue = vec![(None, Mat4::IDENTITY, true)];
        while let Some((parent, matrix, visible)) = queue.pop() {
            if let Some(nodes) = children.get(&parent) {
                for node in nodes {
                    let id = node.id.as_str();
                    let world = matrix * self.local_matrix(node);
                    let shown = visible && node.visible;
                    result.insert(id, (world, shown));
                    queue.push((Some(id), world, shown));
                }
            }
        }
        result
    }
    fn validate(&self) -> Result<()> {
        ensure!(self.version == 3, "Неизвестная версия сцены");
        ensure!(
            self.objects.iter().filter(|o| o.kind == "camera").count() == 1,
            "Сцена должна содержать одну камеру"
        );
        let ids: HashMap<_, _> = self.objects.iter().map(|o| (&o.id, o)).collect();
        ensure!(ids.len() == self.objects.len(), "Повторяется ID");
        ensure!(
            self.objects.iter().filter(|o| o.kind == "light").count() <= MAX_LIGHTS,
            "Максимум {MAX_LIGHTS} источника света"
        );
        for o in &self.objects {
            ensure!(
                matches!(o.kind.as_str(), "model" | "group" | "camera" | "light")
                    && !o.id.is_empty(),
                "Недопустимый объект"
            );
            for component in o.components.values().flatten() {
                ensure!(
                    component.params.is_object(),
                    "Ожидаются параметры компонента"
                );
            }
            let mut seen = HashSet::from([&o.id]);
            let mut p = o.parent.as_ref();
            while let Some(id) = p {
                ensure!(seen.insert(id), "Цикл иерархии");
                p = ids.get(id).context("Родитель не найден")?.parent.as_ref();
            }
            ensure!(
                o.position
                    .iter()
                    .chain(&o.rotation)
                    .chain(&o.scale)
                    .all(|n| n.is_finite()),
                "Некорректный Transform"
            );
            if o.kind == "camera" {
                ensure!(
                    (5.0..=120.).contains(&o.number("fov", 30.))
                        && o.number("near", 0.05) > 0.
                        && o.number("far", 100.) > o.number("near", 0.05)
                        && o.number("frameHeight", 1.) > 0.
                        && o.number("frameWidth", 1.) > 0.,
                    "Некорректная камера"
                );
            }
            if o.kind == "light" {
                ensure!(
                    o.fields
                        .get("lightType")
                        .is_none_or(|v| matches!(v.as_str(), Some("point" | "directional")))
                        && (0. ..=20.).contains(&o.number("intensity", 1.))
                        && (0.01..=1000.).contains(&o.number("range", DEFAULT_LIGHT_RANGE))
                        && (o.is_point_light()
                            || CONE_ANGLE_RANGE.contains(&o.number("coneAngle", DEFAULT_CONE_ANGLE)))
                        && o.light_color().iter().all(|c| (0. ..=1.).contains(c)),
                    "Некорректные настройки света"
                );
            }
        }
        Ok(())
    }
    fn next_id(&self) -> String {
        (self.objects.len() + 1..)
            .map(|i| format!("obj{i}"))
            .find(|id| self.get(id).is_err())
            .unwrap()
    }
    fn subtree(&self, id: &str) -> HashSet<String> {
        let mut set = HashSet::from([id.to_owned()]);
        loop {
            let n = set.len();
            for o in &self.objects {
                if o.parent.as_ref().is_some_and(|p| set.contains(p)) {
                    set.insert(o.id.clone());
                }
            }
            if n == set.len() {
                return set;
            }
        }
    }
    fn apply(&mut self, req: &Value, project: &Project) -> Result<Value> {
        let definitions = &project.definitions;
        let id = req["id"].as_str().unwrap_or("");
        match req["op"].as_str().unwrap_or("") {
            "batch" => {
                let mut result = Value::Null;
                for op in req["operations"].as_array().context("operations")? {
                    result = self.apply(op, project)?;
                    self.validate()?;
                }
                Ok(result)
            }
            "add" => {
                let mut obj = req["object"].clone();
                ensure!(obj.is_object(), "object должен быть объектом JSON");
                let id = self.next_id();
                obj["id"] = json!(id);
                if obj["name"].is_null() {
                    obj["name"] = json!(obj["file"].as_str().unwrap_or("Группа"));
                }
                const IDLE: &str = "animations/idle/Idle.fbx";
                if obj["type"] == "model"
                    && obj.get("animation").is_none()
                    && obj["file"].as_str().is_some_and(|file| file.to_ascii_lowercase().ends_with(".vrm"))
                    && project.assets.contains_key(IDLE)
                {
                    obj["animation"] = json!(IDLE);
                }
                let object: Object = serde_json::from_value(obj)?;
                if object.kind == "light" {
                    self.extra.insert("sceneLighting".into(), Value::Bool(true));
                }
                self.objects.push(object);
                Ok(json!(id))
            }
            "group" => {
                let selected: HashSet<_> = req["ids"]
                    .as_array()
                    .context("ids")?
                    .iter()
                    .filter_map(Value::as_str)
                    .collect();
                ensure!(!selected.is_empty(), "Выберите объекты для группы");
                let mut roots = Vec::new();
                for object in &self.objects {
                    if !selected.contains(object.id.as_str()) {
                        continue;
                    }
                    let mut ancestor = object.parent.as_deref();
                    let mut covered = false;
                    while let Some(id) = ancestor {
                        if selected.contains(id) {
                            covered = true;
                            break;
                        }
                        ancestor = self.get(id)?.parent.as_deref();
                    }
                    if !covered {
                        roots.push(object.clone());
                    }
                }
                ensure!(!roots.is_empty(), "Выбранные объекты исчезли из сцены");
                let mut parent = roots[0].parent.clone();
                if roots.iter().any(|o| o.parent != parent) {
                    parent = None;
                }
                let id = self.next_id();
                let group: Object = serde_json::from_value(
                    json!({"type":"group","id":id,"name":"Группа","parent":parent}),
                )?;
                let index = self
                    .objects
                    .iter()
                    .position(|o| o.id == roots[0].id)
                    .unwrap_or(self.objects.len());
                self.objects.insert(index, group);
                for object in roots {
                    if object.parent == parent {
                        self.objects
                            .iter_mut()
                            .find(|o| o.id == object.id)
                            .unwrap()
                            .parent = Some(id.clone());
                    } else {
                        self.apply(
                            &json!({"op":"reparent","id":object.id,"parent":id}),
                            project,
                        )?;
                    }
                }
                Ok(json!(id))
            }
            "update" => {
                let o = self.objects.iter_mut().find(|x| x.id == id).context("id")?;
                *o = o.patched(&req["patch"])?;
                Ok(json!(id))
            }
            "remove" | "duplicate" => {
                let root = self.get(id)?.clone();
                let ids = self.subtree(id);
                ensure!(
                    !self
                        .objects
                        .iter()
                        .any(|o| ids.contains(&o.id) && o.kind == "camera"),
                    "Операция затрагивает камеру"
                );
                if req["op"] == "remove" {
                    self.objects.retain(|x| !ids.contains(&x.id));
                    return Ok(Value::Null);
                }
                let original = self
                    .objects
                    .iter()
                    .filter(|x| ids.contains(&x.id))
                    .cloned()
                    .collect::<Vec<_>>();
                let mut map = HashMap::new();
                let start = self.objects.len();
                for mut o in original {
                    let new = self.next_id();
                    map.insert(o.id.clone(), new.clone());
                    o.id = new;
                    self.objects.push(o);
                }
                for o in &mut self.objects[start..] {
                    if o.id == map[&root.id] {
                        o.name.push_str(" (копия)");
                    } else {
                        o.parent = o.parent.as_ref().and_then(|p| map.get(p).cloned());
                    }
                }
                Ok(json!(map[id]))
            }
            "reparent" => {
                let object = self.get(id)?;
                // Reparent the authored transform. Animation is reapplied by local_matrix.
                let world = match object.parent.as_deref() {
                    Some(parent) => self.world(self.get(parent)?).0 * object.matrix(),
                    None => object.matrix(),
                };
                let parent = req["parent"].as_str();
                ensure!(
                    !parent.is_some_and(|p| self.subtree(id).contains(p)),
                    "Цикл"
                );
                let pm = match parent {
                    Some(p) => self.world(self.get(p)?).0,
                    None => Mat4::IDENTITY,
                };
                ensure!(pm.determinant().abs() > 1e-10, "Вырожденный Transform");
                let (s, q, t) = (pm.inverse() * world).to_scale_rotation_translation();
                let (x, y, z) = q.to_euler(EulerRot::XYZ);
                let idx = self.objects.iter().position(|o| o.id == id).unwrap();
                let mut o = self.objects.remove(idx);
                o.parent = parent.map(str::to_owned);
                o.position = t.into();
                o.scale = s.into();
                o.rotation = [x, y, z].map(f32::to_degrees);
                let at = self
                    .objects
                    .iter()
                    .position(|o| Some(o.id.as_str()) == req["before"].as_str())
                    .unwrap_or(self.objects.len());
                self.objects.insert(at, o);
                Ok(json!(id))
            }
            "component" => {
                let object = self.objects.iter_mut().find(|o| o.id == id).context("id")?;
                crate::plugins::edit_component(object, req, definitions)?;
                Ok(Value::Null)
            }
            "mod" | "effect" => {
                let name = req["name"].as_str().context("name")?;
                let map = if req["op"] == "mod" {
                    &mut self.mods
                } else {
                    &mut self.effects
                };
                if req["op"] == "mod" && req["reset"] == true {
                    map.remove(name);
                    return Ok(Value::Null);
                }
                let v = map.entry(name.to_owned()).or_insert_with(|| json!({}));
                ensure!(
                    v.is_object(),
                    "Параметры расширения должны быть объектом JSON"
                );
                for (k, p) in req["patch"].as_object().context("patch")? {
                    v[k] = p.clone();
                }
                if req["op"] == "mod" {
                    crate::plugins::normalize_ranges(&definitions[name], v, Some(&req["patch"]));
                }
                Ok(Value::Null)
            }
            _ => bail!("Неизвестная операция"),
        }
    }
}
pub fn read(path: &Path) -> Result<Value> {
    Ok(serde_json::from_slice(
        &fs::read(path).with_context(|| path.display().to_string())?,
    )?)
}
pub fn save(path: &Path, value: &impl Serialize) -> Result<()> {
    let mut tmp = NamedTempFile::new_in(path.parent().context("project root")?)?;
    serde_json::to_writer_pretty(&mut tmp, value)?;
    tmp.write_all(b"\n")?;
    tmp.as_file().sync_all()?;
    tmp.persist(path)?;
    Ok(())
}
#[derive(Clone)]
struct History {
    scene: Scene,
    movement: Option<(PathBuf, PathBuf)>,
    group: Option<u64>,
}
pub struct Project {
    pub root: PathBuf,
    pub scene: Scene,
    pub config: Value,
    pub engine: Value,
    pub definitions: Value,
    pub assets: BTreeMap<String, PathBuf>,
    pub revision: u64,
    pub light_preview: Option<Object>,
    undo: VecDeque<History>,
    redo: Vec<History>,
}
impl Project {
    pub fn open(root: PathBuf) -> Result<Self> {
        let config = if root.join("config.json").exists() {
            read(&root.join("config.json"))?
        } else {
            json!({})
        };
        ensure!(config.is_object(), "В config.json ожидается объект JSON");
        let engine_path = root.join("engine.json");
        let engine = if engine_path.exists() {
            read(&engine_path)?
        } else {
            let v = json!({"fps":60,"idleFps":15,"api":true});
            save(&engine_path, &v)?;
            v
        };
        let mut raw = if root.join("scene.json").exists() {
            read(&root.join("scene.json"))?
        } else {
            json!({})
        };
        ensure!(engine.is_object(), "В engine.json ожидается объект JSON");
        ensure!(raw.is_object(), "В scene.json ожидается объект JSON");
        ensure!(
            raw["version"].as_u64().unwrap_or(1) <= 3,
            "Сцена создана более новой версией"
        );
        let assets = catalog(&root)?;
        if !raw["objects"].is_array() {
            let mut objs = vec![];
            if let Some(file) = raw["modelFile"].as_str().or_else(|| {
                assets
                    .keys()
                    .find(|s| s.to_lowercase().ends_with(".vrm"))
                    .map(String::as_str)
            }) {
                let m = &raw["model"];
                let s = m["scale"].as_f64().unwrap_or(1.);
                let mut obj = json!({"id":"model1","type":"model","name":file,"file":file,"animation":raw["animation"],"scale":[s,s,s],"rotation":[0,m["rotationY"].as_f64().unwrap_or(0.),0]});
                for k in ["position", "scale", "rotation"] {
                    if m[k].is_array() {
                        obj[k] = m[k].clone();
                    }
                }
                objs.push(obj);
            }
            raw["objects"] = json!(objs);
        }
        let objs = raw["objects"].as_array_mut().unwrap();
        let mut camera_seen = false;
        objs.retain(|object| {
            if object["type"] != "camera" {
                return true;
            }
            !std::mem::replace(&mut camera_seen, true)
        });
        if !objs.iter().any(|o| o["type"] == "camera") {
            objs.insert(0,json!({"id":"camera","type":"camera","name":"Камера","position":[0,config["camera"]["height"].as_f64().unwrap_or(1.),config["camera"]["distance"].as_f64().unwrap_or(3.2)],"fov":config["camera"]["fov"].as_f64().unwrap_or(30.),"framed":false}));
        }
        let mut ids = HashSet::new();
        for (index, object) in objs.iter_mut().enumerate() {
            ensure!(object.is_object(), "Некорректная запись объекта {index}");
            let mut id = match &object["id"] {
                Value::String(id) if !id.is_empty() => id.clone(),
                Value::Number(number) => number.to_string(),
                _ => format!("o{}", index + 1),
            };
            while !ids.insert(id.clone()) {
                id.push_str(&format!("_{index}"));
            }
            object["id"] = json!(id);
            if !object["name"].is_string() {
                object["name"] = json!(match object["type"].as_str() {
                    Some("camera") => "Камера",
                    Some("model") => "Модель",
                    Some("light") => "Источник света",
                    _ => "Группа",
                });
            }
            if !matches!(object["type"].as_str(), Some("camera" | "model" | "light")) {
                object["type"] = json!("group");
            }
        }
        for object in objs {
            if let Some(parent) = object["parent"].as_u64() {
                object["parent"] = json!(parent.to_string());
            }
            if object["parent"]
                .as_str()
                .is_some_and(|id| !ids.contains(id))
            {
                object["parent"] = Value::Null;
            }
        }
        raw["version"] = json!(3);
        let mut scene: Scene = serde_json::from_value(raw)?;
        if scene.objects.iter().any(|o| o.kind == "light") {
            scene
                .extra
                .insert("sceneLighting".into(), Value::Bool(true));
        }
        for i in 0..scene.objects.len() {
            let object = &scene.objects[i];
            let mut seen = HashSet::from([object.id.as_str()]);
            let mut parent = object.parent.as_deref();
            while let Some(id) = parent {
                if !seen.insert(id) {
                    scene.objects[i].parent = None;
                    break;
                }
                parent = scene.get(id)?.parent.as_deref();
            }
        }
        let definitions = crate::plugins::definitions(&root);
        for (name, values) in &mut scene.mods {
            crate::plugins::normalize_ranges(&definitions[name], values, None);
        }
        scene.validate()?;
        Ok(Self {
            definitions,
            root,
            scene,
            config,
            engine,
            assets,
            revision: 0,
            light_preview: None,
            undo: VecDeque::new(),
            redo: Vec::new(),
        })
    }
    pub fn preview_light(&mut self, op: &Value) -> Result<()> {
        let light = self.scene.get(op["id"].as_str().context("id")?)?;
        self.light_preview = Some(light.patched(&op["patch"])?);
        Ok(())
    }

    pub fn display_object<'a>(&'a self, object: &'a Object) -> &'a Object {
        self.light_preview
            .as_ref()
            .filter(|p| p.id == object.id)
            .unwrap_or(object)
    }

    pub fn lights(&self) -> Option<Vec<Light>> {
        self.scene.lights(self.light_preview.as_ref())
    }

    pub fn edit(&mut self, op: &Value) -> Result<Value> {
        let kind = op["op"].as_str();
        let mut next = self.scene.clone();
        let mut movement = None;
        if kind == Some("asset.move") {
            let file = op["file"].as_str().context("file")?;
            let base = self.root.join("assets").canonicalize()?;
            let local = base.join(file.strip_prefix("assets/").unwrap_or(file));
            let from = if local.is_file() { local } else {
                self.asset(file).context("Файл не найден")?.clone()
            }.canonicalize()?;
            ensure!(from.starts_with(&base) && from.is_file(), "Файл вне assets");
            let dir = base
                .join(op["folder"].as_str().context("folder")?)
                .canonicalize()?;
            ensure!(dir.starts_with(&base) && dir.is_dir(), "Папка вне assets");
            let name = if let Some(name) = op["name"].as_str() {
                ensure!(
                    !name.trim().is_empty() && !name.contains(['\\', '/', ':', '\0']),
                    "Недопустимое имя файла"
                );
                let filename = Path::new(name);
                let old_extension = from.extension().unwrap_or_default().to_string_lossy();
                let new_extension = filename.extension().unwrap_or_default().to_string_lossy();
                ensure!(old_extension.eq_ignore_ascii_case(&new_extension), "Сохраните расширение файла");
                filename.as_os_str()
            } else {
                from.file_name().context("filename")?
            };
            let to = dir.join(name);
            if from == to {
                return Ok(Value::Null);
            }
            ensure!(!to.exists(), "Файл уже существует");
            let old = from
                .strip_prefix(&base)?
                .to_string_lossy()
                .replace('\\', "/");
            let new = to.strip_prefix(&base)?.to_string_lossy().replace('\\', "/");
            let matches_source = |reference: &str| {
                reference == old
                    || self
                        .asset(reference)
                        .is_some_and(|p| p.canonicalize().is_ok_and(|p| p == from))
            };
            for o in &mut next.objects {
                for v in [&mut o.file, &mut o.animation].into_iter().flatten() {
                    if matches_source(v) {
                        *v = new.clone();
                    }
                }
            }
            fn rewrite(v: &mut Value, matches: &impl Fn(&str) -> bool, new: &str) {
                match v {
                    Value::String(s) if matches(s) => *s = new.into(),
                    Value::Array(a) => a.iter_mut().for_each(|v| rewrite(v, matches, new)),
                    Value::Object(m) => m.values_mut().for_each(|v| rewrite(v, matches, new)),
                    _ => {}
                }
            }
            for object in &mut next.objects {
                for component in object.components.values_mut().flatten() {
                    rewrite(&mut component.params, &matches_source, &new);
                }
            }
            for v in next.mods.values_mut() {
                rewrite(v, &matches_source, &new);
            }
            movement = Some((from, to));
        }
        let result = match kind {
            Some("asset.move") => Value::Null,
            Some("undo") | Some("redo") => {
                let entry = if kind == Some("undo") {
                    self.undo.back()
                } else {
                    self.redo.last()
                }
                .context("История пуста")?;
                next = entry.scene.clone();
                movement = entry.movement.clone();
                Value::Null
            }
            _ => next.apply(op, self)?,
        };
        next.root_motion.clone_from(&self.scene.root_motion);
        next.root_motion.retain(|id, _| next.objects.iter().any(|o|
            o.id == *id && o.fields.get("applyRootMotion") == Some(&Value::Bool(true))));
        next.phases.clone_from(&self.scene.phases);
        next.phases
            .retain(|id, _| next.objects.iter().any(|o| &o.id == id));
        next.validate()?;
        if next == self.scene && movement.is_none() {
            return Ok(result);
        }
        if let Some((from, to)) = &movement {
            move_asset(from, to)?;
        }
        if let Err(err) = save(&self.root.join("scene.json"), &next) {
            if let Some((from, to)) = &movement {
                move_asset(to, from)?;
            }
            return Err(err);
        }
        if let Some((from, to)) = &movement {
            let base = self.root.join("assets");
            let relative = |p: &Path| {
                p.strip_prefix(&base)
                    .map(|p| p.to_string_lossy().replace('\\', "/"))
            };
            if let (Ok(old), Ok(new)) = (relative(from), relative(to)) {
                if self.assets.remove(&old).is_some() {
                    self.assets.insert(new, to.clone());
                }
            } else if let Ok(index) = catalog(&self.root) {
                self.assets = index;
            }
        }
        let prev = History {
            scene: std::mem::replace(&mut self.scene, next),
            movement: movement.map(|(a, b)| (b, a)),
            group: if kind == Some("update") {
                op["historyGroup"].as_u64()
            } else {
                None
            },
        };
        if kind == Some("undo") {
            self.undo.pop_back();
            self.redo.push(prev);
        } else {
            if kind == Some("redo") {
                self.redo.pop();
            } else {
                self.redo.clear();
            }
            if prev.group.is_none() || self.undo.back().and_then(|entry| entry.group) != prev.group
            {
                self.undo.push_back(prev);
            }
            if self.undo.len() > 100 {
                self.undo.pop_front();
            }
        }
        self.revision += 1;
        Ok(result)
    }
    pub fn asset(&self, name: &str) -> Option<&PathBuf> {
        let name = name.replace('\\', "/");
        let name = name.strip_prefix("assets/").unwrap_or(&name);
        self.assets.get(name).or_else(|| {
            if name.starts_with("mods/") {
                return None;
            }
            // Older scenes and SDK clients can still refer to clips by their old paths.
            let filename = name.rsplit('/').next()?;
            self.assets.iter()
                .filter(|(_, path)| path.file_name().and_then(|s| s.to_str())
                    .is_some_and(|base| base.eq_ignore_ascii_case(filename)))
                .min_by_key(|(key, _)| key.starts_with("mods/"))
                .map(|(_, path)| path)
        })
    }
}
fn move_asset(from: &Path, to: &Path) -> Result<()> {
    let source = crate::root_motion::file(from);
    let dest = crate::root_motion::file(to);
    ensure!(!dest.try_exists()?, "В папке уже есть настройки Root Transform для этого файла");
    let settings = source.try_exists()?;
    crate::windows::move_file(from, to)?;
    if settings && let Err(err) = crate::windows::move_file(&source, &dest) {
        crate::windows::move_file(to, from)?;
        return Err(err);
    }
    Ok(())
}
pub fn catalog(root: &Path) -> Result<BTreeMap<String, PathBuf>> {
    catalog_with(root, &crate::extensions::manifests(root))
}

pub fn catalog_with(root: &Path, manifests: &BTreeMap<String, Value>) -> Result<BTreeMap<String, PathBuf>> {
    let mut files = scan(&root.join("assets"))?;
    for name in manifests.keys() {
        if let Ok(assets) = scan(&root.join("mods").join(name).join("assets")) {
            for (file, path) in assets {
                if !crate::avatar::is_model(&path) {
                    files.insert(format!("mods/{name}/{file}"), path);
                }
            }
        }
    }
    Ok(files)
}
pub fn scan(base: &Path) -> Result<BTreeMap<String, PathBuf>> {
    let mut files = BTreeMap::new();
    let mut dirs = vec![base.to_owned()];
    while let Some(d) = dirs.pop() {
        for e in fs::read_dir(d)? {
            let e = e?;
            let p = e.path();
            if e.file_type()?.is_dir() {
                dirs.push(p);
            } else if p
                .extension()
                .and_then(|s| s.to_str())
                .is_some_and(|s| ["vrm", "obj", "anim", "fbx", "unitymotion"].contains(&s.to_lowercase().as_str()))
            {
                files.insert(
                    p.strip_prefix(base)?.to_string_lossy().replace('\\', "/"),
                    p,
                );
            }
        }
    }
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;

    fn project() -> (tempfile::TempDir, Project) {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("assets/models")).unwrap();
        fs::write(dir.path().join("assets/avatar.vrm"), []).unwrap();
        save(
            &dir.path().join("scene.json"),
            &json!({"modelFile":"avatar.vrm","model":{"scale":0.5}}),
        )
        .unwrap();
        let project = Project::open(dir.path().canonicalize().unwrap()).unwrap();
        (dir, project)
    }

    #[test]
    fn idle_is_only_assigned_to_new_vrms_without_explicit_animation() {
        let (_dir, mut p) = project();
        let idle = "animations/idle/Idle.fbx";
        let add = json!({"op":"add","object":{"type":"model","file":"avatar.vrm"}});
        p.edit(&add).unwrap();
        assert_eq!(p.scene.objects.last().unwrap().animation, None);
        p.assets.insert(idle.into(), p.root.join("assets").join(idle));
        p.edit(&json!({"op":"batch","operations":[add]})).unwrap();
        assert_eq!(p.scene.objects.last().unwrap().animation.as_deref(), Some(idle));
        for (file, animation) in [("avatar.vrm", json!("other.anim")), ("avatar.vrm", Value::Null), ("prop.obj", Value::Null)] {
            let mut op = json!({"op":"add","object":{"type":"model","file":file}});
            if file == "avatar.vrm" {
                op["object"]["animation"] = animation.clone();
            }
            p.edit(&op).unwrap();
            assert_eq!(p.scene.objects.last().unwrap().animation.as_deref(), animation.as_str());
        }
    }

    #[test]
    fn removing_local_component_clears_entry_and_supports_undo() {
        let (dir, mut p) = project();
        let add = json!({"op":"component","action":"set","id":"model1","name":"rotation",
            "component":{"enabled":true,"params":{"speed":45}}});
        p.edit(&add).unwrap();
        p.edit(&json!({"op":"component","action":"remove","id":"model1","name":"rotation"})).unwrap();
        let saved = Project::open(dir.path().to_owned()).unwrap();
        assert!(!saved.scene.get("model1").unwrap().components.contains_key("rotation"));
        p.edit(&json!({"op":"undo"})).unwrap();
        assert_eq!(p.scene.get("model1").unwrap().local_params("rotation").unwrap()["speed"], 45);
    }

    #[test]
    fn mod_config_updates_without_replacing_scene_overrides() {
        let (dir, mut p) = project();
        let folder = dir.path().join("mods/example");
        fs::create_dir_all(folder.join("assets")).unwrap();
        for file in ["wave.anim", "idle.fbx"] {
            fs::write(folder.join("assets").join(file), []).unwrap();
        }
        save(&folder.join("plugin.json"), &json!({"scope":"scene","command":["dummy"],
            "component":{"params":{"clips":{"type":"animations","default":[]},
            "speed":{"default":1,"min":0,"max":5}}}})).unwrap();
        p.assets = catalog(dir.path()).unwrap();
        let config = folder.join("config.json");
        save(&config, &json!({"speed":2,"clips":["wave.anim","missing.fbx"]})).unwrap();
        p.definitions = crate::plugins::definitions(dir.path());
        let params = |p: &Project| {
            let values = crate::plugins::params(p, p.scene.get("model1").unwrap(), "example").unwrap();
            crate::plugins::mod_frame_params(p, "example", values)
        };
        assert_eq!(params(&p), json!({"speed":2,"clips":["mods/example/wave.anim"]}));
        p.edit(&json!({"op":"mod","name":"example","patch":{"speed":3}})).unwrap();
        save(&config, &json!({"speed":4,"clips":["idle.fbx"]})).unwrap();
        p.definitions = crate::plugins::definitions(dir.path());
        assert_eq!(params(&p), json!({"speed":3,"clips":["mods/example/idle.fbx"]}));
        p.edit(&json!({"op":"mod","name":"example","reset":true})).unwrap();
        assert_eq!(params(&p)["speed"], 4);
        p.edit(&json!({"op":"undo"})).unwrap();
        assert_eq!(params(&p)["speed"], 3);
    }

    #[test]
    fn local_components_survive_reload_and_do_not_change_siblings() {
        let (dir, mut p) = project();
        let folder = dir.path().join("mods/example");
        fs::create_dir_all(&folder).unwrap();
        save(
            &folder.join("plugin.json"),
            &json!({"scope":"scene","command":["dummy"],"component":{"name":"Example"}}),
        )
        .unwrap();
        p.definitions = crate::plugins::definitions(dir.path());
        p.edit(&json!({"op":"mod","name":"example","patch":{"strength":0.4}}))
            .unwrap();
        let other = p.edit(&json!({"op":"duplicate","id":"model1"})).unwrap();
        let strength = |p: &Project, id: &str| {
            crate::plugins::params(p, p.scene.get(id).unwrap(), "example")
                .map(|v| v["strength"].clone())
        };
        let mut edit = json!({"op":"component","action":"set","id":"model1","name":"example",
            "component":{"enabled":true,"params":{"strength":0.9}}});
        p.edit(&edit).unwrap();
        let mut p = Project::open(dir.path().to_owned()).unwrap();
        assert_eq!(strength(&p, "model1"), Some(json!(0.9)));
        assert_eq!(strength(&p, other.as_str().unwrap()), Some(json!(0.4)));
        edit["component"]["enabled"] = json!(false);
        p.edit(&edit).unwrap();
        assert!(strength(&p, "model1").is_none());
        p.edit(&json!({"op":"undo"})).unwrap();
        assert_eq!(strength(&p, "model1"), Some(json!(0.9)));
        edit["action"] = json!("remove");
        p.edit(&edit).unwrap();
        let mut p = Project::open(dir.path().to_owned()).unwrap();
        assert!(strength(&p, "model1").is_none());
        edit["action"] = json!("inherit");
        p.edit(&edit).unwrap();
        assert_eq!(strength(&p, "model1"), Some(json!(0.4)));
        edit["id"] = json!("camera");
        assert!(p.edit(&edit).is_err());
    }

    #[test]
    fn extension_components_validate_targets_and_preserve_settings_when_offline() {
        let (dir, mut p) = project();
        let folder = dir.path().join("mods/wave");
        fs::create_dir_all(&folder).unwrap();
        let manifest = folder.join("plugin.json");
        save(
            &manifest,
            &json!({"command":["dummy"],"component":{"name":"Wave","target":"vrm"}}),
        )
        .unwrap();
        p.definitions = crate::plugins::definitions(dir.path());
        let mut op = json!({"op":"component","action":"set","id":"camera","name":"mod:wave",
            "component":{"enabled":true,"params":{"fade":0.4}}});
        assert!(p.edit(&op).is_err());
        op["id"] = json!("model1");
        p.edit(&op).unwrap();
        save(
            &manifest,
            &json!({"enabled":false,"component":{"name":"Wave"}}),
        )
        .unwrap();
        let p = Project::open(dir.path().to_owned()).unwrap();
        assert!(p.definitions["mod:wave"].is_null());
        let local = p
            .scene
            .get("model1")
            .unwrap()
            .local_params("mod:wave")
            .unwrap();
        assert_eq!(local["fade"], json!(0.4));
    }

    #[test]
    fn root_motion_is_inherited_and_transient(){
        let (_dir,mut p)=project();
        p.edit(&json!({"op":"update","id":"model1","patch":{"applyRootMotion":true}})).unwrap();
        let child=p.edit(&json!({"op":"add","object":{"type":"light","parent":"model1","position":[0,0,1]}})).unwrap();
        let saved=serde_json::to_value(&p.scene).unwrap();
        p.scene.root_motion.insert("model1".into(),crate::root_motion::Delta{p:Vec3::X,q:Quat::from_rotation_y(std::f32::consts::FRAC_PI_2)});
        let worlds=p.scene.worlds();
        assert!(worlds["model1"].0.w_axis.truncate().distance(Vec3::X*0.5)<1e-5);
        assert!(worlds[child.as_str().unwrap()].0.w_axis.truncate().distance(Vec3::X)<1e-5);
        assert_eq!(serde_json::to_value(&p.scene).unwrap(),saved);
        let before = p.scene.worlds()["model1"].0;
        let group = p.edit(&json!({"op":"add","object":{"type":"group","position":[2,0,1]}})).unwrap();
        p.edit(&json!({"op":"reparent","id":"model1","parent":group})).unwrap();
        assert!(p.scene.worlds()["model1"].0.abs_diff_eq(before, 1e-5));
        p.scene.root_motion.get_mut("model1").unwrap().p.z = 2.;
        let moved = p.scene.worlds()["model1"].0;
        p.edit(&json!({"op":"undo"})).unwrap();
        assert!(p.scene.worlds()["model1"].0.abs_diff_eq(moved, 1e-5));
    }
    #[test]
    fn directional_light_uses_world_transform_and_saved_cone_settings() {
        let (_dir, mut p) = project();
        let parent = p
            .edit(&json!({"op":"add","object":{"type":"group","rotation":[0,90,0],"position":[2,0,0]}}))
            .unwrap();
        let light = p
            .edit(&json!({"op":"add","object":{
                "type":"light","lightType":"directional","parent":parent,"position":[0,0,1]
            }}))
            .unwrap();
        let lights = p.lights().unwrap();
        let source = &lights[0];
        assert!(Vec3::from_slice(&source.position_range).distance(Vec3::new(3., 0., 0.)) < 1e-5);
        assert!(Vec3::from_slice(&source.cone_rows[2]).distance(Vec3::X) < 1e-5);
        assert_eq!(source.position_range[3], DEFAULT_LIGHT_RANGE);
        assert_eq!(source.cone_rows[0][3], (DEFAULT_CONE_ANGLE.to_radians() * 0.5).cos());

        let edit = json!({"op":"update","id":light,"patch":{
            "position":[0,2,0],"rotation":[0,-90,0],"scale":[2,4,0.5],"range":8,"coneAngle":90
        }});
        let scene_path = p.root.join("scene.json");
        let original_file = fs::read(&scene_path).unwrap();
        let original_revision = p.revision;
        p.preview_light(&edit).unwrap();
        assert_eq!(fs::read(&scene_path).unwrap(), original_file);
        assert_eq!(p.revision, original_revision);
        let object = p.display_object(p.scene.get(light.as_str().unwrap()).unwrap());
        let cone = object.light_cone(p.scene.world(object).0).unwrap();
        assert!((cone.depth() - 4.).abs() < 1e-5);
        let [x, y] = cone.radii();
        assert!((x.length() - 16.).abs() < 1e-4);
        assert!((y.length() - 32.).abs() < 1e-4);
        assert!((cone.scaled_angle(90.) - 151.9275).abs() < 0.001);
        assert!((cone.local_angle(cone.scaled_angle(90.)) - 90.).abs() < 0.001);
        let preview = p.lights().unwrap();
        assert!(Vec3::from_slice(&preview[0].position_range).distance(Vec3::new(2., 2., 0.)) < 1e-5);

        p.light_preview = None;
        p.edit(&edit).unwrap();
        let saved = Project::open(p.root.clone()).unwrap();
        let lights = saved.lights().unwrap();
        let source = &lights[0];
        assert!(Vec3::from_slice(&source.position_range).distance(Vec3::new(2., 2., 0.)) < 1e-5);
        for (row, expected) in source.cone_rows.iter().zip([Vec3::X * 0.5, Vec3::Y * 0.25, Vec3::Z * 2.]) {
            assert!(Vec3::from_slice(row).distance(expected) < 1e-5);
        }
        assert_eq!(source.position_range[3], 8.);
        assert_eq!(source.cone_rows[0][3], std::f32::consts::FRAC_1_SQRT_2);
        p.edit(&json!({"op":"undo"})).unwrap();
        assert_eq!(fs::read(&scene_path).unwrap(), original_file);
    }

    #[test]
    fn rotation_and_light_pulse_are_transient() {
        let (_dir, mut p) = project();
        p.edit(
            &json!({"op":"component","action":"set","name":"rotation","id":"model1",
            "component":{"enabled":true,"params":{"speed":90}}}),
        )
        .unwrap();
        let light = p
            .edit(&json!({"op":"add","object":{"type":"light","intensity":2}}))
            .unwrap();
        p.edit(
            &json!({"op":"component","action":"set","name":"pulse","id":light,
            "component":{"enabled":true,"params":{"frequency":0.5,"depth":0.75}}}),
        )
        .unwrap();
        let saved = serde_json::to_value(&p.scene).unwrap();
        p.scene.advance_components(1.);
        assert!((p.scene.worlds()["model1"].0.z_axis.x - 0.5).abs() < 0.001);
        assert!((p.lights().unwrap()[0].color_intensity[3] - 0.5).abs() < 0.001);
        assert_eq!(serde_json::to_value(&p.scene).unwrap(), saved);
    }

    #[test]
    fn asset_undo_and_redo_preserve_legacy_reference() {
        let (_dir, mut p) = project();
        assert_eq!(p.scene.get("model1").unwrap().scale, [0.5; 3]);
        p.edit(&json!({"op":"asset.move","file":"avatar.vrm","folder":"models"}))
            .unwrap();
        assert_eq!(
            p.scene.get("model1").unwrap().file.as_deref(),
            Some("models/avatar.vrm")
        );
        assert!(p.root.join("assets/models/avatar.vrm").is_file());
        p.edit(&json!({"op":"undo"})).unwrap();
        assert!(p.root.join("assets/avatar.vrm").is_file());
        assert_eq!(
            p.scene.get("model1").unwrap().file.as_deref(),
            Some("avatar.vrm")
        );
        p.edit(&json!({"op":"redo"})).unwrap();
        assert!(p.root.join("assets/models/avatar.vrm").is_file());
    }

    #[test]
    fn invalid_batch_keeps_revision_and_scene() {
        let (_dir, mut p) = project();
        let before = p.scene.clone();
        assert!(
            p.edit(&json!({"op":"batch","operations":[
                {"op":"update","id":"model1","patch":{"name":"changed"}},
                {"op":"reparent","id":"model1","parent":"model1"}
            ]}))
            .is_err()
        );
        assert_eq!(p.revision, 0);
        assert_eq!(p.scene, before);
        assert!(p.edit(&json!({"op":"add","object":"invalid"})).is_err());
    }

    #[test]
    fn grouping_keeps_world_transform_and_can_be_undone() {
        let (_dir, mut p) = project();
        let parent = p
            .edit(&json!({"op":"add","object":{"type":"group","position":[1.,2.,3.]}}))
            .unwrap();
        p.edit(&json!({"op":"reparent","id":"model1","parent":parent}))
            .unwrap();
        p.edit(&json!({"op":"update","id":"model1","patch":{"position":[1.,0.,0.]}}))
            .unwrap();
        let previous = p.scene.world(p.scene.get("model1").unwrap()).0;
        let group = p.edit(&json!({"op":"group","ids":["model1"]})).unwrap();
        assert_eq!(
            p.scene.get("model1").unwrap().parent.as_deref(),
            group.as_str()
        );
        assert_eq!(p.scene.world(p.scene.get("model1").unwrap()).0, previous);
        p.edit(&json!({"op":"undo"})).unwrap();
        assert_eq!(
            p.scene.get("model1").unwrap().parent.as_deref(),
            parent.as_str()
        );
    }
}
