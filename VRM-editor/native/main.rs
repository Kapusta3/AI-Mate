#![cfg_attr(windows, windows_subsystem = "windows")]

mod animation;
mod audio;
mod api;
mod avatar;
mod extensions;
mod pose;
mod ground;
mod mixer;
mod plugins;
mod project;
mod render;
mod secondary;
mod viewport;
mod windows;

mod app;
mod asset_preview;
mod preview_player;
mod root_motion;
mod unity_motion;
mod editor;
mod editor_project;
mod runtime;
use anyhow::{Context, Result, bail};
use eframe::egui;
use std::{
    env, fs,
    path::{Path, PathBuf},
};

fn root() -> Result<PathBuf> {
    let args: Vec<_> = env::args_os().collect();
    if let Some(i) = args.iter().position(|v| v == "--project") {
        return Ok(fs::canonicalize(
            args.get(i + 1).context("--project требует путь")?,
        )?);
    }
    for base in [
        env::current_dir()?,
        env::current_exe()?
            .parent()
            .unwrap_or(Path::new("."))
            .to_path_buf(),
    ] {
        for p in base.ancestors() {
            if p.join("assets").is_dir()
                && (p.join("config.json").is_file() || p.join("engine.json").is_file())
            {
                return Ok(p.to_owned());
            }
        }
    }
    bail!("Проект не найден. Укажите --project <папка>.")
}
fn validate(p: &project::Project) -> Result<()> {
    let mut avatars = vec![];
    let mut model_count = 0;
    for (k, path) in &p.assets {
        if avatar::is_model(path) {
            let avatar = avatar::load(path).with_context(|| k.clone())?;
            println!(
                "{k}: {} meshes, {} humanoid bones",
                avatar.parts.len(),
                avatar.rig.human.len()
            );
            model_count += 1;
            if !avatar::is_obj(path) {
                avatars.push(avatar);
            }
        }
    }
    let mut failures = vec![];
    let mut count = 0;
    for (k, path) in &p.assets {
        if avatar::is_model(path) {
            continue;
        }
        let mut error = String::new();
        let ok = avatars
            .iter()
            .any(|a| match animation::load(path, &a.rig, &p.config) {
                Ok(c) => {
                    let mut pose = a.rig.base.clone();
                    c.sample(c.duration * 0.41, &mut pose);
                    pose.iter().all(|t| t.matrix().is_finite())
                }
                Err(e) => {
                    error = format!("{e:#}");
                    false
                }
            });
        if ok {
            count += 1
        } else {
            failures.push(format!("{k}: {error}"));
        }
    }
    println!("{model_count} models, {count} compatible animation clips");
    anyhow::ensure!(failures.is_empty(), "{}", failures.join("\n"));
    Ok(())
}
fn run() -> Result<()> {
    let root = root()?;
    if env::args().any(|s| s == "--validate") {
        return validate(&project::Project::open(root)?);
    }
    let lock = fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(root.join(".ai-mate.lock"))?;
    lock.try_lock().context("Этот проект уже открыт AI Mate")?;
    let project = project::Project::open(root)?;
    let editor = env::args().any(|s| s == "--editor");
    let window = &project.config["window"];
    let dimension = |key: &str, fallback: f64| {
        window[key].as_f64().unwrap_or(fallback).clamp(100., 16384.) as f32
    };
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("AI Mate")
            .with_icon(editor::window_icon())
            .with_inner_size([dimension("width", 520.), dimension("height", 720.)])
            .with_min_inner_size([100., 100.])
            .with_transparent(true)
            .with_decorations(false)
            .with_always_on_top()
            .with_taskbar(false),
        depth_buffer: 24,
        // The frame loop already limits FPS. Waiting for vblank in each
        // viewport serializes two swaps whenever the editor is open.
        vsync: project.engine["vsync"].as_bool().unwrap_or(false),
        persist_window: false,
        ..Default::default()
    };
    eframe::run_native(
        "AI Mate",
        opts,
        Box::new(move |cc| Ok(Box::new(app::App::new(cc, project, editor)?))),
    )
    .map_err(|e| anyhow::anyhow!("{e}"))
}
fn main() {
    let validate = env::args_os().any(|arg| arg == "--validate");
    if validate {
        unsafe {
            use windows_sys::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
            AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
    if let Err(e) = run() {
        if validate {
            eprintln!("{e:#}");
        } else {
            use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR};
            let message: Vec<u16> = format!("{e:#}\0").encode_utf16().collect();
            unsafe {
                MessageBoxW(std::ptr::null_mut(), message.as_ptr(), windows_sys::w!("AI Mate"), MB_ICONERROR);
            }
        }
        std::process::exit(1);
    }
}
