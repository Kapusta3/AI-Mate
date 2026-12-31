use crate::{
    api::Host,
    editor::{self, Editor},
    project::{Project, save},
    render::{self, Draw, Renderer},
    runtime::{self, Runtime},
    windows,
};
use anyhow::{Context, Result, bail, ensure};
use eframe::egui;
use glam::{Mat4, Quat, Vec2, Vec3};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
        mpsc::Receiver,
    },
    time::{Duration, Instant},
};
use windows_sys::Win32::Foundation::POINT;

fn frame_rate(engine: &Value, empty: bool, active: bool, quiet: Duration) -> u64 {
    let fps = engine["fps"].as_u64().unwrap_or(60).clamp(1, 240);
    let idle = engine["idleFps"].as_u64().unwrap_or(15).clamp(1, fps);
    if empty && !active {
        idle
    } else if !active && quiet >= Duration::from_secs(5) {
        // Keep visible animation smooth and allow the desktop overlay to wake quickly.
        engine["restFps"].as_u64().unwrap_or(30).clamp(idle, fps)
    } else {
        fps
    }
}

#[test]
fn resting_overlay_wakes_immediately() {
    let cfg = json!({"fps":60, "idleFps":15});
    let quiet = Duration::from_secs(6);
    assert_eq!(frame_rate(&cfg, false, false, quiet), 30);
    assert_eq!(frame_rate(&cfg, false, true, quiet), 60);
    assert_eq!(frame_rate(&cfg, true, false, quiet), 15);
    assert_eq!(frame_rate(&json!({"fps":10}), false, false, quiet), 10);
}

// Advance from the scheduled time so timer jitter does not accumulate.
// Drop missed deadlines instead of rendering a burst of catch-up frames.
fn next_frame(previous: Option<Instant>, now: Instant, period: Duration) -> Instant {
    let candidate = previous.unwrap_or(now) + period;
    if candidate <= now + period / 2 || candidate > now + period {
        now + period
    } else {
        candidate
    }
}

#[test]
fn frame_clock_absorbs_jitter_and_skips_stalls() {
    let t = Instant::now();
    let step = Duration::from_secs_f64(1. / 60.);
    let late = t + Duration::from_millis(1);
    assert_eq!(next_frame(Some(t), late, step), t + step);
    let stalled = t + Duration::from_secs(1);
    assert_eq!(next_frame(Some(t), stalled, step), stalled + step);
    assert_eq!(next_frame(None, t, step), t + step);
}

fn drag_delta(start: POINT, end: POINT) -> Option<(i32, i32)> {
    let (dx, dy) = (end.x - start.x, end.y - start.y);
    (dx.abs() + dy.abs() > 4).then_some((dx, dy))
}

#[test]
fn short_gestures_use_the_release_position() {
    let start = POINT { x: -230, y: 170 };
    assert_eq!(drag_delta(start, POINT { x: -228, y: 172 }), None);
    assert_eq!(drag_delta(start, POINT { x: -236, y: 170 }), Some((-6, 0)));
}

struct Drag {
    pressed_at: Instant,
    lifted: bool,
    id: String,
    start: POINT,
    x: i32,
    y: i32,
    moved: bool,
}

impl Drag {
    fn lift(&mut self, elapsed: Duration) -> bool {
        if self.moved || elapsed < Duration::from_millis(200) {
            return false;
        }
        self.lifted = true;
        self.moved = true;
        true
    }

    fn begin_motion(&mut self, press: Option<POINT>, end: POINT) -> bool {
        if self.moved {
            return false;
        }
        // Polling can see the button before WM_LBUTTONDOWN reaches the window.
        // Use the message position even when it arrives one frame later.
        if let Some(origin) = press {
            self.start = origin;
        }
        self.moved = drag_delta(self.start, end).is_some();
        self.moved
    }
}

#[test]
fn delayed_press_preserves_fast_drag() {
    let end = POINT { x: 956, y: 837 };
    let mut drag = Drag { id: String::new(), start: end, x: 0, y: 0, moved: false,
        pressed_at: Instant::now(), lifted: false };
    assert!(!drag.lift(Duration::from_millis(199)));
    assert!(!drag.begin_motion(None, end));
    assert!(drag.begin_motion(Some(POINT { x: 962, y: 837 }), end));
    assert_eq!(drag.start.x, 962);
    assert!(!drag.begin_motion(None, end));
    assert!(!drag.lift(Duration::from_millis(200)));
    drag.moved = false;
    assert!(drag.lift(Duration::from_millis(200)));
    assert!(drag.lifted);
}
struct DragMotion {
    id: String,
    position: Vec2,
    target: Vec2,
    roll: f32,
    limit: f32,
    smooth: bool,
}

impl DragMotion {
    fn advance(&mut self, dt: f32) {
        let before = self.position;
        // Keep subpixel precision until SetWindowPos. Bound lag on fast flicks.
        let lag = (self.target - before) * (-34. * dt).exp();
        self.position = if self.smooth && lag.length_squared() > 0.16 {
            self.target - lag.clamp_length_max(56.)
        } else {
            self.target
        };
        // Clockwise around the camera's Z axis points the head to screen right.
        let speed = (self.position.x - before.x) / dt.max(0.001);
        let desired = -self.limit * (speed / 720.).tanh();
        self.roll += (desired - self.roll) * -(-16. * dt).exp_m1();
    }

    fn apply(&self, draw: &mut Draw, camera: Quat) {
        let Some(&hips) = draw.avatar.rig.human.get("hips") else { return };
        let pivot = (draw.model * draw.pose[hips]).w_axis.truncate();
        let turn = Mat4::from_axis_angle(camera * Vec3::Z, self.roll);
        draw.model = Mat4::from_translation(pivot) * turn
            * Mat4::from_translation(-pivot) * draw.model;
    }
}

#[test]
fn drag_motion_follows_pointer_and_settles() {
    for fps in [30, 60, 120] {
        let dt = 1. / fps as f32;
        let mut m = DragMotion {
            id: String::new(), position: Vec2::ZERO, target: Vec2::ZERO,
            roll: 0., limit: 18_f32.to_radians(), smooth: true,
        };
        for direction in [1., -1.] {
            for _ in 0..fps / 2 {
                m.target.x += direction * 720. * dt;
                m.advance(dt);
                assert!(m.position.distance(m.target) <= 56.01);
            }
            let up = Quat::from_rotation_z(m.roll) * Vec3::Y;
            assert!(up.x * direction > 0.2 && m.roll.abs() <= m.limit);
        }
        for _ in 0..fps {
            m.advance(dt);
        }
        assert_eq!(m.position, m.target);
        assert!(m.roll.abs() < 0.0001);
    }
}

pub struct App {
    watch_at: Instant,
    last_active: Instant,
    deadline: Option<Instant>,
    last_cursor: Option<(i32, i32)>,
    tray_settings: (Value, Value),
    project: Project,
    speakers: crate::audio::Speakers,
    api: Option<Host>,
    renderer: Arc<Mutex<Renderer>>,
    runtime: Runtime,
    editor: Editor,
    overlay_topmost: bool,
    last_raise: Option<Instant>,
    hwnd: isize,
    hotkeys: Receiver<windows::Action>,
    tray_state: Arc<Mutex<crate::plugins::TrayState>>,
    presses: Receiver<windows::PointerButton>,
    hit: Arc<AtomicUsize>,
    editing: bool,
    drag: Option<Drag>,
    drag_motion: Option<DragMotion>,
    primary_down: bool,
    input_bottom: Option<i32>,
    surfaces: Vec<windows::Surface>,
    last_scan: Option<(Instant, isize)>,
    last: Instant,
    last_click: Option<(Instant, String)>,
    events: VecDeque<Value>,
    seq: u64,
    hover: Option<String>,
    last_size: [u32; 2],
    started: Instant,
}
impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, project: Project, editor: bool) -> Result<Self> {
        let RawWindowHandle::Win32(h) = cc.window_handle()?.as_raw() else {
            bail!("Windows required")
        };
        let hwnd = h.hwnd.get();
        let ed = Editor::new(&project.root, editor);
        let renderer = Renderer::new(
            cc.gl.as_ref().context("Требуется OpenGL")?,
            ed.antialiasing(),
        )?;
        let api = if project.engine["api"] != false {
            Some(Host::start(&project.root)?)
        } else {
            None
        };
        let tray_state = Arc::new(Mutex::new(crate::plugins::tray_state(&project)));
        let (hotkeys, presses) = windows::attach(hwnd, cc.egui_ctx.clone(), tray_state.clone(), &project.root);
        Ok(Self {
            watch_at: Instant::now(),
            last_active: Instant::now(),
            deadline: None,
            last_cursor: None,
            tray_settings: (Value::Null, Value::Null),
            project,
            speakers: Default::default(),
            api,
            renderer: Arc::new(Mutex::new(renderer)),
            runtime: Runtime::new(),
            editor: ed,
            overlay_topmost: true,
            last_raise: None,
            hwnd,
            hotkeys,
            tray_state,
            presses,
            hit: Arc::new(AtomicUsize::new(0)),
            editing: false,
            drag: None,
            drag_motion: None,
            primary_down: false,
            input_bottom: None,
            surfaces: vec![],
            last_scan: None,
            last: Instant::now(),
            last_click: None,
            events: VecDeque::new(),
            seq: 0,
            hover: None,
            last_size: [0; 2],
            started: Instant::now(),
        })
    }
    fn event(&mut self, kind: &str, id: &str) {
        self.seq += 1;
        let p = windows::cursor();
        self.events
            .push_back(json!({"seq":self.seq,"event":kind,"id":id,"x":p.x,"y":p.y}));
        if self.events.len() > 512 {
            self.events.pop_front();
        }
    }
    fn api_call(&mut self, req: &Value, ctx: &egui::Context) -> Result<Value> {
        let p = &req["params"];
        let id = p["id"].as_str().unwrap_or("");
        let method = req["method"].as_str().context("method")?;
        match method {
            "performance" => Ok(self.renderer.lock().unwrap().frame_stats.snapshot()),
            "info" => Ok(
                json!({
                    "api":1, "version":env!("CARGO_PKG_VERSION"),
                    "editorOpen":self.editor.open,
                    "ready":self.runtime.ready(), "revision":self.project.revision,
                    "uptime":self.started.elapsed().as_secs_f32(),
                    "errors":self.runtime.errors,
                    "mods":self.api.as_ref().map(|h|h.plugins.running_names()),
                    "pluginErrors":self.api.as_ref().map(|h|&h.plugins.errors),
                    "shaderError":self.renderer.lock().unwrap().shader_error
                }),
            ),
            "audio.play" => {
                ensure!(
                    self.project.scene.get(id)?.kind == "model",
                    "Expected model"
                );
                self.speakers.play(
                    &self.project.root,
                    id,
                    p["file"].as_str().context("file")?,
                    p["volume"].as_f64().unwrap_or(1.) as f32,
                )?;
                Ok(json!(true))
            }
            "audio.stop" => {
                self.speakers.stop(id);
                Ok(json!(true))
            }
            "pose.frame" => {
                let models = self.runtime.pose_frame(&self.project, p)?;
                let pos = windows::cursor();
                let rect = windows::bounds(self.hwnd);
                let pointer = (pos.x >= rect.left
                    && pos.x < rect.right
                    && pos.y >= rect.top
                    && pos.y < rect.bottom)
                    .then_some([pos.x - rect.left, pos.y - rect.top]);
                let mut frame = json!({"models":models,"pointer":pointer,"cursor":[pos.x,pos.y],
                    "drag":self.drag.as_ref().filter(|d|d.moved).map(|d|&d.id),
                    "lifted":self.drag.as_ref().is_some_and(|d|d.lifted),
                    "pressed":self.primary_down,
                    "paused":self.editor.open && self.editor.paused,
                    "drag_origin":self.drag.as_ref().map(|d|[d.x + pos.x - d.start.x, d.y + pos.y - d.start.y]),
                    "editing":self.editing,"seq":self.seq,"time":self.started.elapsed().as_secs_f64()});
                if let Some(after) = p["after"].as_u64() {
                    frame["events"] = json!(
                        self.events
                            .iter()
                            .rev()
                            .take_while(|e| e["seq"].as_u64().unwrap_or(0) > after)
                            .collect::<Vec<_>>()
                    );
                }
                if p["desktop"] == true {
                    let foreground = windows::foreground();
                    if self.last_scan.is_none_or(|(time, previous)| {
                        previous != foreground || time.elapsed() >= Duration::from_millis(100)
                    }) {
                        self.surfaces = windows::surfaces(self.hwnd);
                        self.last_scan = Some((Instant::now(), foreground));
                    }
                    let surfaces:Vec<_>=self.surfaces.iter().filter_map(|s|{
                        let (r,edge)=if Some(s.id as i64)==p["track"].as_i64(){windows::surface_geometry(s.id)?}else{(s.rect,s.edge)};
                        Some(json!({"id":s.id,"edge":edge,"rect":[r.left,r.top,r.right,r.bottom],"taskbar":s.taskbar}))
                    }).collect();
                    frame["desktop"] = json!({"origin":[rect.left,rect.top],"size":[rect.right-rect.left,rect.bottom-rect.top],
                        "floor":windows::floor(POINT{x:(rect.left+rect.right)/2,y:(rect.top+rect.bottom)/2}),
                        "cursor_floor":windows::floor(pos),"surfaces":surfaces});
                }
                Ok(frame)
            }
            "scene.get" => Ok(serde_json::to_value(&self.project.scene)?),
            "assets.list" => Ok(json!(self.project.assets.keys().collect::<Vec<_>>())),
            "scene.edit" => {
                if let Some(rev) = p["revision"].as_u64() {
                    ensure!(rev == self.project.revision, "revision conflict");
                }
                let result = self.project.edit(&p["operation"])?;
                self.event("scene_changed", id);
                Ok(result)
            }
            "events" => {
                let after = p["after"].as_u64().unwrap_or(0);
                Ok(
                    json!({"cursor":self.seq,"revision":self.project.revision,"events":self.events.iter().filter(|v|v["seq"].as_u64().unwrap_or(0)>after).collect::<Vec<_>>()}),
                )
            }
            "speech.level" => {
                let model = self.project.scene.get(id)?;
                ensure!(model.kind == "model", "Требуется модель");
                let level = p["level"].as_f64().context("level")?;
                ensure!((0.0..=1.).contains(&level), "level 0..1");
                self.runtime.overrides.entry(id.to_owned()).or_default().speech =
                    (level > 0.).then(|| (Instant::now(), level as f32));
                Ok(Value::Null)
            }
            "animation.play" | "effect.tint" | "bone.rotate" | "expression.set" | "model.reset"
            | "animation.get" => {
                let model = self.project.scene.get(id)?;
                ensure!(model.kind == "model", "Требуется модель");
                if matches!(method, "animation.play" | "bone.rotate" | "expression.set") {
                    ensure!(
                        !model.file.as_deref().is_some_and(crate::avatar::is_obj),
                        "Для этой команды требуется VRM"
                    );
                }
                let e = self.runtime.overrides.entry(id.to_owned()).or_default();
                match method {
                    "animation.play" => {
                        let clip = p["clip"].as_str().context("clip")?;
                        let file = self.project.asset(clip).context("Анимация не найдена")?;
                        ensure!(
                            file.extension()
                                .is_some_and(|x| x.eq_ignore_ascii_case("fbx")
                                    || x.eq_ignore_ascii_case("unitymotion")
                                    || x.eq_ignore_ascii_case("anim")),
                            "Ожидалась анимация"
                        );
                        e.source = None;
                        e.clip = Some((clip.into(), p["once"].as_bool().unwrap_or(false)));
                        e.fade = p["fade"].as_f64().unwrap_or(0.).clamp(0., 1.) as f32;
                        e.blend_out = 0.;
                    }
                    "effect.tint" => {
                        let rgba: [f32; 4] = serde_json::from_value(p["rgba"].clone())?;
                        ensure!(rgba.iter().all(|v| (0.0..=1.).contains(v)), "rgba 0..1");
                        e.tint = Some(rgba);
                    }
                    "bone.rotate" => {
                        let bone = p["bone"].as_str().context("bone")?;
                        let xyz: [f32; 3] = serde_json::from_value(p["degrees"].clone())?;
                        e.bones.insert(bone.into(), xyz);
                    }
                    "expression.set" => {
                        let name = p["name"].as_str().context("name")?;
                        let weight = p["weight"].as_f64().context("weight")?;
                        ensure!((0.0..=1.).contains(&weight), "weight 0..1");
                        e.expressions.insert(name.into(), weight as f32);
                    }
                    "animation.get" => return Ok(json!(self.runtime.playing(id))),
                    _ => *e = Default::default(),
                }
                Ok(Value::Null)
            }
            "effect.register" | "effect.remove" | "effect.params" => {
                let name = p["name"].as_str().context("name")?;
                ensure!((1..=64).contains(&name.len()), "name");
                let mut r = self.renderer.lock().unwrap();
                let params: [f32; 4] = serde_json::from_value(
                    p.get("params").cloned().unwrap_or(json!([0, 0, 0, 0])),
                )?;
                if method == "effect.params" {
                    r.extensions.get_mut(name).context("effect")?.1 = params;
                } else {
                    let source = if method == "effect.remove" {
                        None
                    } else {
                        let s = p["fragment"].as_str().context("fragment")?;
                        ensure!(s.len() < 64 * 1024, "shader length");
                        Some(s)
                    };
                    r.set_effect(name, source, params);
                }
                Ok(Value::Null)
            }
            "tray.open" => {
                windows::open_tray(self.hwnd);
                Ok(Value::Null)
            }
            "overlay.closeForUpdate" => {
                // Check and close on the UI thread, without closing an editing session.
                if self.editor.open {
                    return Ok(json!("editor"));
                }
                self.action(5, ctx)?;
                Ok(json!("closing"))
            }
            "editor.open" => {
                self.editor.open = true;
                Ok(Value::Null)
            }
            _ => bail!("Неизвестный метод {method}"),
        }
    }
    fn action(&mut self, n: u32, ctx: &egui::Context) -> Result<()> {
        match n {
            1 => self.editor.open = true,
            2 => self.editing = !self.editing,
            3 => {
                if let Some(o) = self.project.scene.objects.iter().find(|o| {
                    o.kind == "model" && !o.file.as_deref().is_some_and(crate::avatar::is_obj)
                }) {
                    let files = self
                        .project
                        .assets
                        .keys()
                        .filter(|s| !crate::avatar::is_model(s))
                        .collect::<Vec<_>>();
                    if !files.is_empty() {
                        let i = files
                            .iter()
                            .position(|f| o.animation.as_ref() == Some(*f))
                            .map_or(0, |i| (i + 1) % files.len());
                        self.project.edit(
                            &json!({"op":"update","id":o.id,"patch":{"animation":files[i]}}),
                        )?;
                    }
                }
            }
            4 => {
                self.editor.finish_light_edit(&mut self.project);
                let revision = self.project.revision;
                self.project = Project::open(self.project.root.clone())?;
                self.project.revision = revision + 1;
                self.runtime = Runtime::new();
                self.input_bottom = None;
            }
            5 => {
                self.editor.finish_light_edit(&mut self.project);
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            7 | 9 => crate::plugins::toggle(&mut self.project, if n == 7 { "ps1" } else { "vhs" })?,
            8 => {
                windows::toggle_autostart(&self.project.root)?;
            }
            _ => {}
        }
        Ok(())
    }
    fn interactions(&mut self, draws: &[Draw], size: [f32; 2]) {
        let rect = windows::bounds(self.hwnd);
        let cur = windows::cursor();
        let local = [(cur.x - rect.left) as f32, (cur.y - rect.top) as f32];
        let inside = local[0] >= 0. && local[1] >= 0. && local[0] < size[0] && local[1] < size[1];
        if !inside {
            self.hit.store(0, Ordering::Relaxed);
        }
        let target = self
            .hit
            .load(Ordering::Relaxed)
            .checked_sub(1)
            .and_then(|i| draws.get(i));
        let hit = inside && target.is_some() && self.input_bottom.is_none_or(|y| cur.y < y);
        let id = target
            .map(|d| d.id.clone())
            .or_else(|| draws.first().map(|d| d.id.clone()));
        let new_hover = if hit { id.clone() } else { None };
        if self.hover != new_hover {
            if let Some(prev) = self.hover.take() {
                self.event("hoverend", &prev);
            }
            if let Some(s) = &new_hover {
                self.event("hoverstart", s);
            }
            self.hover = new_hover;
        }
        windows::passthrough(self.hwnd, !(hit || self.editing || self.drag.is_some()));
        let is_down = windows::down();
        let pressed = is_down && !self.primary_down;
        self.primary_down = is_down;
        let mut window_press = None;
        let mut release = None;
        for event in self.presses.try_iter() {
            match event {
                windows::PointerButton::Press(point) => {
                    window_press = Some(point);
                    release = None;
                }
                windows::PointerButton::Release(point) => release = Some(point),
            }
        }
        let start = window_press.or_else(|| {
            (inside && (hit || self.editing) && pressed && windows::owns_cursor(self.hwnd, cur))
                .then_some(cur)
        });
        if self.drag.is_none()
            && let Some(start) = start
            && (self.editing || self.input_bottom.is_none_or(|y| start.y < y))
        {
            if is_down {
                windows::capture_pointer(self.hwnd);
            }
            self.drag_motion = None;
            self.drag = Some(Drag {
                pressed_at: Instant::now(),
                lifted: false,
                id: id.unwrap_or_default(),
                start,
                x: rect.left,
                y: rect.top,
                moved: false,
            });
        }
        if let Some(mut drag) = self.drag.take() {
            if !is_down {
                windows::release_pointer(self.hwnd);
            }
            // GetAsyncKeyState may already report "up" while WM_LBUTTONUP is
            // queued behind this repaint. Preserve a same-frame flick for mods.
            let end = if is_down { cur } else { release.unwrap_or(cur) };
            let began = drag.begin_motion(window_press, end)
                || (is_down && !self.editing
                    && self.runtime.layers(&drag.id).any(|l| l.tags.iter().any(|t| t == "hold-lift"))
                    && drag.lift(drag.pressed_at.elapsed()));
            if began {
                self.event("dragstart", &drag.id);
            }
            if drag.moved && (is_down || release.is_some() || began) {
                let x = drag.x + (end.x - drag.start.x);
                let y = drag.y + (end.y - drag.start.y);
                let snapped = self.runtime.placement(&drag.id).is_some_and(|p| p.during_drag);
                if snapped {
                    self.drag_motion = None;
                } else {
                    if self.drag_motion.is_none() && !self.editing
                        && let Some(params) = self.project.scene.objects.iter()
                            .find(|o| o.id == drag.id)
                            .and_then(|o| crate::plugins::params(&self.project, o, "drag-animation"))
                    {
                        let position = Vec2::new(rect.left as f32, rect.top as f32);
                        self.drag_motion = Some(DragMotion {
                            id: drag.id.clone(), position, target: position, roll: 0.,
                            limit: (params["lean"].as_f64().unwrap_or(18.) as f32)
                                .clamp(0., 30.).to_radians(),
                            smooth: params["throwEnabled"] != true,
                        });
                    }
                    if let Some(motion) = &mut self.drag_motion {
                        motion.target = Vec2::new(x as f32, y as f32);
                    } else if x != rect.left || y != rect.top {
                        windows::move_to(self.hwnd, x, y);
                    }
                    if x != rect.left || y != rect.top {
                        self.event("drag", &drag.id);
                    }
                }
            }
            if is_down || began {
                self.drag = Some(drag);
            } else if drag.moved {
                self.event("dragend", &drag.id);
            } else {
                self.event("click", &drag.id);
                if self.last_click.as_ref().is_some_and(|(t, id)| {
                    id == &drag.id && t.elapsed() < Duration::from_millis(450)
                }) {
                    self.event("dblclick", &drag.id);
                    self.last_click = None;
                } else {
                    self.last_click = Some((Instant::now(), drag.id));
                }
            }
        }
    }
}
impl eframe::App for App {
    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        [0.; 4]
    }
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        // Pointer events can wake egui ahead of the scheduled redraw.
        // Never block input for a long idle interval or busy-wait.
        if let Some(deadline) = self.deadline {
            let wait = deadline.saturating_duration_since(Instant::now());
            if !wait.is_zero() && wait <= Duration::from_millis(17) {
                std::thread::sleep(wait);
            }
        }
        let now = Instant::now();
        let dt = (now - self.last).as_secs_f32().min(0.1);
        self.last = now;
        if !self.editor.open || !self.editor.paused { self.project.scene.advance_components(dt); }
        while let Ok(n) = self.hotkeys.try_recv() {
            let result = match n {
                windows::Action::Command(id) => self.action(id, ctx),
                windows::Action::Mod(key) if self.project.definitions[&key]["kind"] == "mod" => {
                    crate::plugins::toggle(&mut self.project, &key)
                }
                _ => Ok(()),
            };
            if let Err(e) = result {
                self.editor.message = e.to_string();
            }
        }
        for _ in 0..16 {
            let Some(call) = self.api.as_ref().and_then(|h| h.calls.try_recv().ok()) else {
                break;
            };
            let result = match self.api_call(&call.req, ctx) {
                Ok(v) => json!({"result":v}),
                Err(e) => json!({"error":e.to_string()}),
            };
            let _ = call.reply.send(result);
        }
        if self.watch_at.elapsed() > Duration::from_secs(1) {
            self.watch_at = now;
            let root = &self.project.root;
            let manifests = crate::extensions::manifests(root);
            let definitions = crate::plugins::definitions_with(root, &manifests);
            if definitions != self.project.definitions {
                self.runtime.invalidate_metadata();
                self.project.definitions = definitions;
            }
            if let Ok(assets) = crate::project::catalog_with(root, &manifests)
                && assets != self.project.assets
            {
                self.runtime.invalidate_metadata();
                self.project.assets = assets;
            }
            if let Some(host) = &mut self.api {
                host.plugins.sync_with(root, &host.path, &manifests);
            }
        }
        let cur = windows::cursor();
        let rect = windows::bounds(self.hwnd);
        let size = [
            (rect.right - rect.left).max(1) as f32,
            (rect.bottom - rect.top).max(1) as f32,
        ];
        let pv = runtime::lens(&self.project, size[0] / size[1]);
        let cam = self
            .project
            .scene
            .objects
            .iter()
            .find(|o| o.kind == "camera")
            .unwrap();
        let view = crate::pose::CursorView {
            origin: [rect.left as f32, rect.top as f32].into(),
            size: size.into(),
            projection: pv,
            camera_rotation: self
                .project
                .scene
                .world(cam)
                .0
                .to_scale_rotation_translation()
                .1,
        };
        let mut draws = self.runtime.step(&mut self.project, dt, &view, self.editor.open && self.editor.paused);
        let cam = self
            .project
            .scene
            .objects
            .iter()
            .find(|o| o.kind == "camera")
            .unwrap();
        if cam.fields.get("framed") != Some(&Value::Bool(true)) && cam.parent.is_none() {
            if let Some((c, r)) = editor::bounds(&draws) {
                let op = json!({"op":"update","id":cam.id,"patch":{"position":[c.x,c.y,c.z+r*3.],"framed":true}});
                if let Err(e) = self.project.edit(&op) {
                    self.editor.message = e.to_string();
                }
            }
        }
        let pv = runtime::lens(&self.project, size[0] / size[1]);
        let ready = self.runtime.ready();
        let was_dragging = self.drag.as_ref().is_some_and(|d| d.moved);
        if ready {
            self.interactions(&draws, size);
        } else {
            windows::passthrough(self.hwnd, true);
            self.hit.store(0, Ordering::Relaxed);
        }
        if self.editing || !ready {
            self.drag_motion = None;
        }
        if let Some(motion) = &mut self.drag_motion {
            motion.advance(dt);
            let position = motion.position.round().as_ivec2();
            if position.x != rect.left || position.y != rect.top {
                windows::move_to(self.hwnd, position.x, position.y);
            }
            if let Some(draw) = draws.iter_mut().find(|d| d.id == motion.id) {
                motion.apply(draw, view.camera_rotation);
            }
            if self.drag.is_none() && motion.position == motion.target && motion.roll.abs() < 0.0002 {
                self.drag_motion = None;
            }
        }
        // Interactions can move the overlay during a model drag.
        let mut rect = windows::bounds(self.hwnd);
        self.input_bottom = None;
        let mut keep_topmost = false;
        // Mod replies may still describe the surface before a short drag.
        // Keep the drop position until mods have sampled the release.
        if !self.editing && (self.drag.is_some() || !was_dragging) {
            for draw in &mut draws {
                if let Some(out) = self.runtime.placement(&draw.id) {
                    if let Some(drag) = &self.drag
                        && (!drag.moved || drag.id != draw.id || !out.during_drag)
                    {
                        continue;
                    }
                    let mut position = out.position;
                    let mut input_bottom = out.input_bottom;
                    let mut occlusion = out.occlusion;
                    if let Some(anchor) = &out.surface {
                        let Some((surface, edge)) = windows::surface_geometry(anchor.id) else {
                            break; // Let the mod handle detachment on its next update.
                        };
                        let dx = surface.left.saturating_sub(anchor.left);
                        let dy = edge.saturating_sub(anchor.edge);
                        input_bottom = input_bottom.map(|y| y.saturating_add(dy));
                        position = position.map(|[x, y]| [x.saturating_add(dx), y.saturating_add(dy)]);
                        if let Some([x, y]) = position
                            && occlusion.is_some()
                        {
                            occlusion = (edge < surface.bottom).then(|| [
                                (surface.left as f32 - x as f32) / size[0],
                                1. - (surface.bottom as f32 - y as f32) / size[1],
                                (surface.right as f32 - x as f32) / size[0],
                                1. - (edge as f32 - y as f32) / size[1],
                            ]);
                        }
                    }
                    self.input_bottom = input_bottom;
                    draw.arm_occlusion = occlusion;
                    keep_topmost = out.topmost;
                    if let Some([x, y]) = position
                        && (x != rect.left || y != rect.top)
                    {
                        self.drag_motion = None;
                        windows::move_to(self.hwnd, x, y);
                        rect = windows::bounds(self.hwnd);
                    }
                    break;
                }
            }
        }
        self.speakers.update(self.hwnd, &draws, pv, size);
        let effect = self
            .project
            .scene
            .objects
            .iter()
            .find(|o| o.kind == "camera")
            .and_then(|o| crate::plugins::params(&self.project, o, "ps1"))
            .map(|v| if v.is_object() { v.clone() } else { json!({}) });
        let pointer =
            (cur.x >= rect.left && cur.x < rect.right && cur.y >= rect.top && cur.y < rect.bottom)
                .then_some((cur.x - rect.left, rect.bottom - cur.y - 1));
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                let rect = ui.max_rect();
                render::draw(
                    ui,
                    rect,
                    self.renderer.clone(),
                    pv,
                    draws.clone(),
                    effect.clone(),
                    render::ViewOptions {
                        present: ready,
                        vhs: crate::plugins::vhs(&self.project),
                        view: render::View::Overlay,
                        lights: self.project.lights(),
                        grid: false,
                        selected: None,
                        pick: pointer.filter(|_| ready).map(|pixel| render::Pick {
                            pixel,
                            result: self.hit.clone(),
                            immediate: false,
                        }),
                    },
                );
                if ready && !self.editing {
                    let scale = rect.width() / size[0];
                    for (index, draw) in draws.iter().enumerate() {
                        for layer in self.runtime.layers(&draw.id) {
                            for shape in &layer.overlay {
                                shape.paint(ui, rect.min, scale, &self.project.root);
                            }
                            if !layer.cursor.is_empty() && self.hit.load(Ordering::Relaxed) == index + 1
                                && let Some(pos) = ui.ctx().pointer_hover_pos() {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::None);
                                for shape in &layer.cursor {
                                    shape.paint(ui, pos, scale, &self.project.root);
                                }
                            }
                        }
                    }
                }
                if self.editing {
                    ui.painter().rect_stroke(
                        rect,
                        0.,
                        egui::Stroke::new(1f32, egui::Color32::LIGHT_BLUE),
                        egui::StrokeKind::Inside,
                    );
                    for (corner, dir) in [
                        (rect.left_top(), egui::ResizeDirection::NorthWest),
                        (rect.right_top(), egui::ResizeDirection::NorthEast),
                        (rect.left_bottom(), egui::ResizeDirection::SouthWest),
                        (rect.right_bottom(), egui::ResizeDirection::SouthEast),
                    ] {
                        let area = egui::Rect::from_center_size(corner, egui::vec2(24., 24.));
                        ui.painter()
                            .rect_filled(area, 2., egui::Color32::LIGHT_BLUE);
                        if ui
                            .interact(area, ui.id().with(dir as u8), egui::Sense::drag())
                            .drag_started()
                        {
                            self.drag = None;
                            windows::release_pointer(self.hwnd);
                            ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(dir));
                        }
                    }
                }
            });
        let mut editor_focused = false;
        if self.editor.open {
            let renderer = self.renderer.clone();
            ctx.show_viewport_immediate(
                egui::ViewportId::from_hash_of("editor"),
                egui::ViewportBuilder::default()
                    .with_title("AI Mate · Редактор сцены")
                    .with_icon(crate::editor::window_icon())
                    .with_inner_size([1220., 780.])
                    .with_min_inner_size([850., 580.]),
                |ctx, _| {
                    editor_focused = ctx.input(|i| i.viewport().focused.unwrap_or(false));
                    self.editor.show(
                        ctx,
                        &mut self.project,
                        &mut self.runtime,
                        renderer.clone(),
                        &draws,
                        effect.clone(),
                    )
                },
            );
        }
        let editor_focused = editor_focused && self.editor.open;
        let topmost = keep_topmost || !editor_focused;
        // Explorer and other topmost windows can move ahead without changing our style.
        let refresh_topmost = keep_topmost
            && self.last_raise.is_none_or(|t| now.duration_since(t) >= Duration::from_millis(100));
        if topmost != self.overlay_topmost || refresh_topmost {
            windows::set_topmost(self.hwnd, topmost);
            self.overlay_topmost = topmost;
            self.last_raise = keep_topmost.then_some(now);
        } else if !keep_topmost {
            self.last_raise = None;
        }
        let logical = ctx.screen_rect().size();
        let sz = [logical.x.round() as u32, logical.y.round() as u32];
        if self.last_size != [0; 2] && self.last_size != sz && sz[0] > 60 && sz[1] > 60 {
            let mut cfg = self.project.config.clone();
            cfg["window"] = json!({"width":sz[0],"height":sz[1]});
            if save(&self.project.root.join("config.json"), &cfg).is_ok() {
                self.project.config = cfg;
            }
        }
        self.last_size = sz;
        let settings = &self.project.config;
        if self.watch_at == now || self.tray_settings.0 != settings["disabledMods"]
            || self.tray_settings.1 != settings["effects"]
        {
            self.tray_settings = (settings["disabledMods"].clone(), settings["effects"].clone());
            let state = crate::plugins::tray_state(&self.project);
            *self.tray_state.lock().unwrap() = state;
        }
        let moved = self.last_cursor.replace((cur.x, cur.y)) != Some((cur.x, cur.y));
        let active = !ready || self.editing || self.editor.open || self.drag.is_some()
            || self.hover.is_some() || moved || self.runtime.busy();
        if active {
            self.last_active = now;
        }
        let fps = frame_rate(&self.project.engine, draws.is_empty(), active, self.last_active.elapsed());
        let period = Duration::from_secs_f64(1. / fps as f64);
        let deadline = next_frame(self.deadline, now, period);
        self.deadline = Some(deadline);
        // At interactive rates use one high-resolution wait instead of two timers.
        if period <= Duration::from_millis(17) {
            ctx.request_repaint();
            return;
        }
        // egui 0.31 subtracts predicted_dt from delayed repaint requests.
        // Leave the last few milliseconds to the high-resolution sleep above.
        let delay = deadline.saturating_duration_since(Instant::now())
            .saturating_sub(Duration::from_millis(4));
        let predicted = Duration::from_secs_f32(ctx.input(|i| i.predicted_dt));
        ctx.request_repaint_after(delay + predicted);
    }
}
