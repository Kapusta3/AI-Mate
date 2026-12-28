use crate::{
    animation::{self, Clip},
    avatar::{self, Avatar, Transform},
    mixer::{Mixer, Playback},
    pose::{CursorView, Layer, Placement},
    project::Project,
    render::Draw,
};
use glam::{Mat4, Quat, Vec3};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::{Duration, Instant},
};

type Key = (PathBuf, Option<PathBuf>);

#[derive(serde::Serialize)]
struct HeadView {
    joint: [f32; 2],
    crown: [f32; 2],
    height: f32,
    arm_px: f32,
    face: [f32; 2],
    facing: f32,
    hips: Option<[f32; 2]>,
    feet: Option<f32>,
    floor_y: f32,
}

fn head_view(draw: &Draw, view: &CursorView) -> Option<HeadView> {
    let rig = &draw.avatar.rig;
    let head = *rig.human.get("head")?;
    let world = draw.model * draw.pose[head];
    let up =
        (world * rig.rest[head].inverse()).transform_vector3(Vec3::Y * draw.avatar.crown_height);
    let joint = crate::runtime::landmark(draw, "head", view.projection, view.size.into())?;
    let clip = view.projection * (world.w_axis + up.extend(0.));
    if clip.w <= 0. || clip.z.abs() > clip.w {
        return None;
    }
    let crown = [
        (1. + clip.x / clip.w) * view.size.x * 0.5,
        (1. - clip.y / clip.w) * view.size.y * 0.5,
    ];
    let height =
        up.length() * view.projection.transpose().y_axis.truncate().length() * view.size.y * 0.5
            / clip.w;
    let size = view.size.into();
    let arm_length = ["leftUpperArm", "leftLowerArm", "leftHand"].map(|name|
        rig.human.get(name).map(|&i| rig.rest[i].w_axis.truncate()));
    let arm_px = if let [Some(a), Some(b), Some(c)] = arm_length {
        height * (a.distance(b) + b.distance(c)) / draw.avatar.crown_height.max(0.001)
    } else { height * 2.5 };
    let face = match (
        landmark(draw, "leftEye", view.projection, size),
        landmark(draw, "rightEye", view.projection, size),
    ) {
        (Some(l), Some(r)) => [(l[0] + r[0]) * 0.5, (l[1] + r[1]) * 0.5],
        _ => joint,
    };
    let forward = if rig.vrm0 { Vec3::NEG_Z } else { Vec3::Z };
    let facing = (world * rig.rest[head].inverse())
        .transform_vector3(forward)
        .normalize_or_zero()
        .dot(view.camera_rotation * Vec3::Z);
    let origin = view.projection * draw.model * Vec3::ZERO.extend(1.);
    (height.is_finite() && height > 0.).then_some(HeadView {
        floor_y: (1. - origin.y / origin.w.max(0.001)) * view.size.y * 0.5,
        joint,
        arm_px,
        crown,
        height,
        face,
        facing,
        hips: landmark(draw, "hips", view.projection, size),
        feet: feet_y(draw, view.projection, size),
    })
}
enum Loaded {
    Avatar(Arc<Avatar>),
    Clip(Arc<Clip>),
}
struct Job {
    key: Key,
    avatar: Option<Arc<Avatar>>,
    config: Value,
}
struct FrameMetadata {
    version: u64,
    revision: u64,
    overrides: Value,
    resolved: Value,
}

struct Actor {
    preview: Option<String>,
    last_draw: Option<Draw>,
    metadata: HashMap<String, FrameMetadata>,
    head_view: Option<HeadView>,
    layers: std::collections::BTreeMap<String, (std::time::Instant, Layer)>,
    spring: crate::secondary::SpringState,
    motion: crate::secondary::ScreenMotion,
    avatar: Arc<Avatar>,
    mixer: Mixer,
    pose: Vec<Transform>,
}
impl Actor {
    fn new(avatar: Arc<Avatar>) -> Self {
        let mut rest = avatar.rig.base.clone();
        for (name, z) in [("leftUpperArm", -1.2), ("rightUpperArm", 1.2)] {
            if let Some(&node) = avatar.rig.human.get(name) {
                rest[node].q = avatar
                    .rig
                    .normalized_rotation(node, Quat::from_rotation_z(z));
            }
        }
        Self {
            preview: None,
            last_draw: None,
            metadata: HashMap::new(),
            head_view: None,
            layers: Default::default(),
            spring: Default::default(),
            motion: Default::default(),
            avatar,
            mixer: Mixer::new(rest.clone()),
            pose: rest,
        }
    }
}
#[derive(Default)]
pub struct Override {
    pub expressions: HashMap<String, f32>,
    pub speech: Option<(Instant, f32)>,
    pub clip: Option<(String, bool)>,
    pub source: Option<String>,
    pub fade: f32,
    pub blend_out: f32,
    pub tint: Option<[f32; 4]>,
    pub bones: HashMap<String, [f32; 3]>,
}
impl Override {
    // Let go of the mouth even if the player exits without sending a final zero.
    fn mouth(&self) -> Option<f32> {
        self.speech.filter(|(at,_)| at.elapsed() < Duration::from_millis(220)).map(|(_,v)|v)
    }
}
#[derive(Default)]
struct Startup {
    prepared: HashSet<String>,
    optional: HashSet<Key>,
    loaded_at: Option<Instant>,
    waiting_since: Option<Instant>,
}

pub struct Runtime {
    startup: Option<Startup>,
    jobs: Sender<Job>,
    done: Receiver<(Key, Result<Loaded, String>)>,
    pending: HashSet<Key>,
    failed: HashSet<Key>,
    avatars: HashMap<PathBuf, Arc<Avatar>>,
    clips: HashMap<Key, Arc<Clip>>,
    root_revision: usize,
    actors: HashMap<String, Actor>,
    pub overrides: HashMap<String, Override>,
    pub errors: Vec<String>,
}
impl Runtime {
    pub fn busy(&self) -> bool {
        self.overrides.values().any(|state| state.clip.is_some() || state.mouth().is_some())
            || self.actors.values().any(|actor| actor.mixer.transitioning())
    }

    pub fn invalidate_metadata(&mut self) {
        for actor in self.actors.values_mut() {
            actor.metadata.clear();
        }
    }

    pub fn ready(&self) -> bool {
        self.startup.is_none()
    }

    pub fn layers(&self, id: &str) -> impl Iterator<Item = &Layer> {
        self.actors
            .get(id)
            .into_iter()
            .flat_map(|actor| actor.layers.values().map(|(_, layer)| layer))
    }

    fn preload(
        &mut self,
        p: &Project,
        object: &crate::project::Object,
        avatar: &Arc<Avatar>,
        path: &std::path::Path,
    ) {
        let Some(startup) = &mut self.startup else {
            return;
        };
        if p.engine["api"] == false || !startup.prepared.insert(object.id.clone()) {
            return;
        }
        for (key, def) in p.definitions.as_object().unwrap() {
            if def["frameMod"] != true {
                continue;
            }
            let Some(settings) = crate::plugins::params(p, object, key) else {
                continue;
            };
            let Some(params) = def["params"].as_object() else {
                continue;
            };
            let folder = key.strip_prefix("mod:").unwrap_or(key);
            for (name, spec) in params {
                let value = settings.get(name).unwrap_or(&spec["default"]);
                let clips = match spec["type"].as_str() {
                    Some("animation") => std::slice::from_ref(value),
                    Some("animations") => value.as_array().map(Vec::as_slice).unwrap_or_default(),
                    _ => continue,
                };
                for clip in clips
                    .iter()
                    .filter_map(Value::as_str)
                    .filter(|s| !s.is_empty())
                {
                    let local = format!("mods/{folder}/{clip}");
                    if let Some(file) = p.assets.get(&local).or_else(|| p.asset(clip)) {
                        let key = (path.to_owned(), Some(file.clone()));
                        if !self.clips.contains_key(&key) && !self.pending.contains(&key) {
                            // A later playback request promotes this job to required.
                            self.startup.as_mut().unwrap().optional.insert(key.clone());
                            self.request(key, Some(avatar.clone()), &p.config);
                        }
                    }
                }
            }
        }
    }

    fn check_startup(&mut self, p: &Project) {
        let Some(startup) = &mut self.startup else {
            return;
        };
        if self.pending.iter().any(|key| !startup.optional.contains(key)) {
            return;
        }
        // A short looping clip can begin another blend before the previous one ends.
        let loaded = startup.loaded_at.get_or_insert_with(Instant::now);
        if startup.waiting_since.is_none()
            && loaded.elapsed() < Duration::from_secs(1)
            && self
                .actors
                .values()
                .any(|a| a.head_view.is_some() && a.mixer.transitioning())
        {
            return;
        }
        let mut missing = Vec::new();
        if p.engine["api"] != false {
            for (id, actor) in &self.actors {
                if actor.head_view.is_none() {
                    continue;
                }
                let Ok(object) = p.scene.get(id) else {
                    continue;
                };
                for (key, def) in p.definitions.as_object().unwrap() {
                    if def["frameMod"] == true
                        && !actor.layers.contains_key(key)
                        && crate::plugins::params(p, object, key).is_some()
                    {
                        missing.push(format!("{key} ({id})"));
                    }
                }
            }
        }
        if !missing.is_empty() {
            let start = startup.waiting_since.get_or_insert_with(Instant::now);
            if start.elapsed() < Duration::from_secs(5) {
                return;
            }
            self.errors.push(format!(
                "Истекло время ожидания первого кадра модов — {}",
                missing.join(", ")
            ));
        }
        self.startup = None;
    }

    pub fn pose_frame(&mut self, p: &Project, req: &Value) -> anyhow::Result<Value> {
        use anyhow::{Context, ensure};
        let key = req["component"].as_str().context("component")?;
        ensure!(
            (key.starts_with("mod:") || p.definitions[key]["kind"] == "mod")
                && p.definitions[key].is_object(),
            "Unknown component"
        );
        let mut layers: HashMap<String, Layer> = serde_json::from_value(req["layers"].clone())?;
        ensure!(layers.values().all(Layer::valid), "Invalid pose");
        let mut models = serde_json::Map::new();
        if self
            .startup
            .as_ref()
            .is_some_and(|s| s.waiting_since.is_none())
        {
            return Ok(Value::Object(models));
        }
        for (id, actor) in &mut self.actors {
            actor.layers.remove(key);
            let Some(head) = &actor.head_view else {
                continue;
            };
            let Ok(object) = p.scene.get(id) else {
                continue;
            };
            let Some(params) = crate::plugins::params(p, object, key) else {
                continue;
            };
            if actor.metadata.get(key).is_none_or(|m| m.revision != p.revision || m.overrides != *params) {
                // Project reload replaces Runtime without restarting mod processes.
                use std::sync::atomic::{AtomicU64, Ordering};
                static NEXT_VERSION: AtomicU64 = AtomicU64::new(1);
                actor.metadata.insert(key.to_owned(), FrameMetadata {
                    version: NEXT_VERSION.fetch_add(1, Ordering::Relaxed),
                    revision: p.revision,
                    overrides: params.clone(),
                    resolved: crate::plugins::mod_frame_params(p, key, params),
                });
            }
            let meta = &actor.metadata[key];
            if let Some(layer) = layers.remove(id) {
                actor
                    .layers
                    .insert(key.to_owned(), (std::time::Instant::now(), layer));
            }
            let mut model = json!({
                "head":head,
                "playing":actor.mixer.playing(),
                "finished":actor.mixer.finished(),
                "tags":actor.layers.values().flat_map(|(_,l)|l.tags.iter()).collect::<Vec<_>>(),
                "busy":self.overrides.get(id).is_some_and(|e|e.clip.is_some())
            });
            // Legacy clients always receive a complete frame.
            if req["knownMetadata"].is_object() {
                model["metadataVersion"] = json!(meta.version);
            }
            if req["knownMetadata"][id].as_u64() != Some(meta.version) {
                model["params"] = meta.resolved.clone();
                model["expressions"] = Value::Array(actor.avatar.expressions.keys().cloned().map(Value::String).collect());
            }
            models.insert(id.clone(), model);
        }
        Ok(Value::Object(models))
    }
    pub fn placement(&self, id: &str) -> Option<&Placement> {
        self.actors
            .get(id)?
            .layers
            .values()
            .filter(|(_, l)| l.placement.is_some())
            .max_by_key(|(_, l)| l.priority)?
            .1
            .placement
            .as_ref()
    }

    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel::<Job>();
        let (result, done) = mpsc::channel();
        let rx = Arc::new(Mutex::new(rx));
        let workers =
            thread::available_parallelism().map_or(1, |n| n.get().saturating_sub(1).clamp(1, 3));
        for _ in 0..workers {
            let rx = rx.clone();
            let result = result.clone();
            thread::spawn(move || {
                loop {
                    let job = rx.lock().unwrap().recv();
                    let Ok(job) = job else { break };
                    let value = std::panic::catch_unwind(|| match (&job.key.1, job.avatar) {
                        (Some(p), Some(a)) => animation::load(p, &a.rig, &job.config)
                            .map(|c| Loaded::Clip(Arc::new(c))),
                        _ => avatar::load(&job.key.0).map(Loaded::Avatar),
                    })
                    .map_err(|_| "Повреждённые или неподдерживаемые данные ассета".to_owned())
                    .and_then(|result| result.map_err(|e| format!("{e:#}")));
                    if result.send((job.key, value)).is_err() {
                        break;
                    }
                }
            });
        }
        Self {
            startup: Some(Startup::default()),
            jobs: tx,
            done,
            pending: HashSet::new(),
            failed: HashSet::new(),
            avatars: HashMap::new(),
            clips: HashMap::new(),
            root_revision: 0,
            actors: HashMap::new(),
            overrides: HashMap::new(),
            errors: vec![],
        }
    }
    fn request(&mut self, key: Key, avatar: Option<Arc<Avatar>>, config: &Value) {
        if !self.failed.contains(&key) && self.pending.insert(key.clone()) {
            let _ = self.jobs.send(Job {
                key,
                avatar,
                config: config.clone(),
            });
        }
    }
    pub fn timeline(&self, id: &str) -> (usize,usize,f32,f32) {
        self.actors[id].mixer.timeline()
    }
    pub fn preview(&mut self, id: &str, name: Option<String>) {
        for (key,actor) in &mut self.actors {
            actor.preview = if key == id { name.clone() } else { None };
        }
    }
    pub fn seek(&mut self, id: &str, frame: usize) {
        let Some(actor) = self.actors.get_mut(id) else { return };
        actor.mixer.seek(frame);
        actor.pose.clone_from(&actor.mixer.pose);
        actor.spring.clear();
        if let Some(draw) = &mut actor.last_draw {
            draw.pose = Arc::new(crate::secondary::simulate(&actor.avatar.rig, &actor.avatar.springs,
                actor.mixer.active_clip(), &mut actor.spring, &mut actor.pose, 1./60.));
        }
    }
    pub fn playing(&self, id: &str) -> Option<&str> {
        self.actors.get(id).map(|a| a.mixer.playing())
    }
    fn playback(
        &mut self,
        project: &Project,
        avatar_key: &std::path::Path,
        avatar: &Arc<Avatar>,
        name: &str,
        once: bool,
        fade: f32,
        apply: bool,
    ) -> Option<Playback> {
        let Some(file) = project.asset(name) else {
            return Some(Playback::default());
        };
        let key = (avatar_key.to_path_buf(), Some(file.clone()));
        if let Some(startup) = &mut self.startup {
            startup.optional.remove(&key);
        }
        if let Some(clip) = self.clips.get(&key) {
            Some(Playback {
                name: name.into(),
                clip: Some(
                    if apply {
                        clip.automatic.as_ref().unwrap_or(clip)
                    } else {
                        clip
                    }
                    .clone(),
                ),
                once,
                fade,
            })
        } else if self.failed.contains(&key) {
            Some(Playback::default())
        } else {
            self.request(key, Some(avatar.clone()), &project.config);
            None
        }
    }
    pub fn step(&mut self, p: &mut Project, dt: f32, view: &CursorView, paused: bool) -> Vec<Draw> {
        let mut deltas = Vec::new();
        p.scene.root_motion.retain(|id, _| {
            p.scene
                .objects
                .iter()
                .any(|o| o.id == *id && o.fields.get("applyRootMotion") == Some(&Value::Bool(true)))
        });
        let revision = crate::root_motion::REVISION.load(std::sync::atomic::Ordering::Acquire);
        if revision != self.root_revision && self.pending.is_empty() {
            self.clips.clear();
            self.failed.retain(|key| key.1.is_none());
            self.root_revision = revision;
        }
        for (key, res) in self.done.try_iter() {
            self.pending.remove(&key);
            match res {
                Ok(Loaded::Avatar(a)) => {
                    self.avatars.insert(key.0, a);
                }
                Ok(Loaded::Clip(c)) => {
                    self.clips.insert(key, c);
                }
                Err(e) => {
                    self.failed.insert(key.clone());
                    self.errors
                        .push(format!("{}: {e}", key.1.unwrap_or(key.0).display()));
                }
            }
        }
        let mut draws = vec![];
        let transforms = p.scene.worlds();
        self.actors
            .retain(|id, _| transforms.contains_key(id.as_str()));
        for actor in self.actors.values_mut() {
            actor.head_view = None;
        }
        self.overrides
            .retain(|id, _| transforms.contains_key(id.as_str()));
        for o in &p.scene.objects {
            let (world, visible) = transforms[o.id.as_str()];
            if !visible && let Some(actor) = self.actors.get_mut(&o.id) {
                actor.layers.clear();
            }
            if !visible || o.kind != "model" {
                continue;
            }
            let Some(path) = o.file.as_deref().and_then(|f| p.asset(f)) else {
                continue;
            };
            let Some(a) = self.avatars.get(path).cloned() else {
                self.request((path.clone(), None), None, &p.config);
                continue;
            };
            if avatar::is_obj(path) {
                self.actors.remove(&o.id);
                draws.push(Draw {
                    id: o.id.clone(),
                    model: world,
                    expressions: HashMap::new(),
                    pose: Arc::new(a.rig.rest.clone()),
                    avatar: a,
                    tint: self
                        .overrides
                        .get(&o.id)
                        .and_then(|e| e.tint)
                        .unwrap_or([1.; 4]),
                    arm_occlusion: None,
                });
                continue;
            }
            let actor = self
                .actors
                .entry(o.id.clone())
                .or_insert_with(|| Actor::new(a.clone()));
            if !Arc::ptr_eq(&actor.avatar, &a) {
                *actor = Actor::new(a.clone());
            }
            if paused && actor.preview.as_deref().is_none_or(|n| n == actor.mixer.playing()) && let Some(last) = &actor.last_draw {
                let mut draw = last.clone();
                draw.model = world * Mat4::from_rotation_y(if a.rig.vrm0 { std::f32::consts::PI } else { 0. });
                actor.head_view = head_view(&draw, view);
                draws.push(draw);
                continue;
            }
            let preview = actor.preview.clone();
            actor.layers.retain(|key, (updated, _)| {
                updated.elapsed().as_millis() <= 250 && crate::plugins::params(p, o, key).is_some()
            });
            let state = self.overrides.entry(o.id.clone()).or_default();
            if state
                .source
                .as_ref()
                .is_some_and(|name| !actor.layers.contains_key(name))
            {
                state.clip = None;
                state.source = None;
            }
            let mut looping = None;
            let mut hold_last = false;
            let mut seated = false;
            let mut priority = i32::MIN;
            let mut one_shot_priority = state
                .source
                .as_ref()
                .and_then(|key| actor.layers.get(key))
                .filter(|_| state.clip.is_some())
                .map_or(i32::MIN, |(_, l)| l.priority);
            let mut transition: Option<f32> = None;
            for (key, (_, layer)) in &mut actor.layers {
                if let Some(duration) = layer.transition {
                    transition = Some(transition.unwrap_or(0.).max(duration.clamp(0., 2.)));
                }
                if let Some(clip) = &layer.loop_clip
                    && layer.priority >= priority
                    && p.asset(clip).is_some()
                {
                    looping = Some((clip.clone(), layer.fade.clamp(0., 2.)));
                    hold_last = layer.hold_last;
                    seated = layer.tags.iter().any(|tag| tag == "seated");
                    priority = layer.priority;
                }
                if let Some(clip) = layer.play.take()
                    && layer.priority >= one_shot_priority
                    && p.asset(&clip).is_some()
                {
                    one_shot_priority = layer.priority;
                    state.clip = Some((clip, true));
                    state.source = Some(key.clone());
                    state.fade = layer.fade.clamp(0., 2.);
                    state.blend_out = layer.blend_out.clamp(0., 2.);
                }
            }
            // A held transition owns the pose even if its own previous gesture
            // is still playing (e.g. losing a window during a seated intro).
            if hold_last || state
                .source
                .as_ref()
                .and_then(|k| actor.layers.get(k))
                .is_some_and(|(_, l)| l.priority < priority)
            {
                state.clip = None;
                state.source = None;
            }
            let mut special = state.clip.clone();
            if special.as_ref().is_some_and(|(clip, _)| {
                p.asset(clip)
                    .is_none_or(|file| self.failed.contains(&(path.clone(), Some(file.clone()))))
            }) {
                self.overrides.entry(o.id.clone()).or_default().clip = None;
                special = None;
            }
            let base_name = looping
                .as_ref()
                .map(|(name, _)| name.as_str())
                .or(o.animation.as_deref())
                .unwrap_or("");
            let (name, once) = special
                .as_ref()
                .map(|(name, once)| (name.as_str(), *once))
                .unwrap_or((base_name, false));
            let (fade, blend_out) = special
                .as_ref()
                .and_then(|_| self.overrides.get(&o.id))
                .map_or((looping.as_ref().map_or(0., |v| v.1), 0.), |state| {
                    (state.fade, state.blend_out)
                });
            let apply = o.fields.get("applyRootMotion") == Some(&Value::Bool(true));
            let request = if let Some(n) = &preview {
                self.playback(p, path, &a, n, false, 0., apply)
            } else {
                self.playback(p, path, &a, name, once || (special.is_none() && hold_last), fade, apply)
            };
            self.preload(p, o, &a, path);
            let playing_override = preview.is_none() && once && self.playing(&o.id) == Some(name);
            let return_to = if once && blend_out > 0. {
                self.playback(p, path, &a, base_name, false, 0., apply)
                    .filter(|_| playing_override)
                    .map(|base| (base, blend_out))
            } else {
                None
            };
            let actor = self.actors.get_mut(&o.id).unwrap();
            let fade = transition.unwrap_or(0.12);
            let height = a
                .rig
                .human
                .get("hips")
                .map_or(1., |&i| a.rig.rest[i].w_axis.y);
            if actor.mixer.step(request, dt, fade, height, return_to) && playing_override {
                self.overrides.entry(o.id.clone()).or_default().clip = None;
            }
            if paused && preview.is_some() {
                actor.mixer.seek(0);
            }
            actor.pose.clone_from(&actor.mixer.pose);
            if apply && preview.is_none() {
                deltas.push((
                    o.id.clone(),
                    actor.mixer.root_delta,
                    !seated && actor.mixer.restores_heading(base_name),
                    if seated { actor.mixer.seated_heading(base_name) } else { None },
                ));
            }
            let ext = self.overrides.get(&o.id);
            if let Some(e) = ext {
                for (name, r) in &e.bones {
                    if let Some(&i) = a.rig.human.get(name) {
                        actor.pose[i].q *= Quat::from_euler(
                            glam::EulerRot::XYZ,
                            r[0].to_radians(),
                            r[1].to_radians(),
                            r[2].to_radians(),
                        );
                    }
                }
            }
            let mut expressions = ext.map(|e| e.expressions.clone()).unwrap_or_default();
            let yaw: f32 = actor
                .layers
                .values()
                .map(|(_, layer)| layer.yaw.to_radians())
                .sum();
            let model = world
                * Mat4::from_rotation_y((if a.rig.vrm0 { std::f32::consts::PI } else { 0. }) + yaw);
            for (_, layer) in actor.layers.values() {
                let weight = actor
                    .layers
                    .values()
                    .filter_map(|(_, l)| l.weights.get(&layer.channel))
                    .product();
                layer.apply(
                    &a.rig,
                    &mut actor.pose,
                    model,
                    view.camera_rotation,
                    &mut expressions,
                    weight,
                );
            }
            if let Some(level) = ext.and_then(Override::mouth) {
                if let Some(name) = ["aa", "a", "A", "Fcl_MTH_A", "mouthOpen"]
                    .into_iter().find(|name| a.expressions.contains_key(*name))
                {
                    let weight = expressions.entry(name.into()).or_default();
                    *weight = weight.max(level);
                }
            }
            // Window translation never appears in local bone matrices.
            let center = view.projection * model.w_axis;
            let w = center.w.max(0.001);
            let pixels = view.size.y * view.projection.transpose().y_axis.truncate().length() / (2. * w);
            let screen = view.origin + view.size * 0.5 * (glam::Vec2::ONE
                + glam::Vec2::new(center.x, -center.y) / w);
            let wind = actor.motion.update(screen, pixels, dt);
            let local = model.to_scale_rotation_translation().1.inverse()
                * (view.camera_rotation * wind);
            draws.push(Draw {
                id: o.id.clone(),
                model,
                expressions,
                pose: Arc::new(crate::secondary::simulate_moving(
                    &a.rig,
                    &a.springs,
                    actor.mixer.active_clip(),
                    &mut actor.spring,
                    &mut actor.pose,
                    dt, local,
                )),
                avatar: a,
                tint: ext.and_then(|e| e.tint).unwrap_or([1.; 4]),
                arm_occlusion: None,
            });
            actor.last_draw = draws.last().cloned();
            actor.head_view = head_view(draws.last().unwrap(), view);
        }
        if !deltas.is_empty() {
            let offsets: Vec<_> = draws
                .iter()
                .map(|d| transforms[d.id.as_str()].0.inverse() * d.model)
                .collect();
            for (id, delta, restore_heading, seated_heading) in deltas {
                let current = p.scene.root_motion.entry(id).or_default();
                *current = current.then(delta);
                if let Some(target) = seated_heading {
                    current.face_seated(target, dt);
                } else if restore_heading {
                    current.restore_heading(dt);
                }
            }
            let updated = p.scene.worlds();
            for (d, offset) in draws.iter_mut().zip(offsets) {
                d.model = updated[d.id.as_str()].0 * offset;
                if let Some(actor) = self.actors.get_mut(&d.id) {
                    actor.head_view = head_view(d, view);
                }
            }
        }
        self.check_startup(p);
        draws
    }
}
pub fn lens(p: &Project, aspect: f32) -> Mat4 {
    let cam = p.scene.objects.iter().find(|o| o.kind == "camera").unwrap();
    let near = cam.number("near", 0.05);
    let frame_aspect = aspect * cam.number("frameWidth", 1.) / cam.number("frameHeight", 1.);
    let angle = (2.
        * ((cam.number("fov", 30.).to_radians() / 2.).tan() * cam.number("frameHeight", 1.))
            .atan())
    .clamp(0.01, 3.13);
    let x = (frame_aspect / aspect).min(1.);
    let y = (aspect / frame_aspect).min(1.);
    Mat4::from_scale(Vec3::new(x, y, 1.))
        * Mat4::perspective_rh_gl(angle, frame_aspect.max(0.01), near, cam.number("far", 100.))
        * p.scene.world(cam).0.inverse()
}
pub fn landmark(draw: &Draw, bone: &str, projection: Mat4, size: [f32; 2]) -> Option<[f32; 2]> {
    let i = *draw.avatar.rig.human.get(bone)?;
    let pos = projection * draw.model * draw.pose[i] * Vec3::ZERO.extend(1.);
    if pos.w <= 0. {
        return None;
    }
    Some([
        (pos.x / pos.w + 1.) * size[0] / 2.,
        (1. - pos.y / pos.w) * size[1] / 2.,
    ])
}
pub fn feet_y(draw: &Draw, projection: Mat4, size: [f32; 2]) -> Option<f32> {
    ["leftFoot", "rightFoot", "leftToes", "rightToes"]
        .into_iter()
        .filter_map(|bone| landmark(draw, bone, projection, size).map(|p| p[1]))
        .reduce(f32::max)
}
