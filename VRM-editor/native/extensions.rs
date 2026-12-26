use anyhow::{Context, Result};
use serde_json::Value;
use std::os::windows::process::CommandExt;
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    path::{Path, PathBuf},
    process::{Child, Command},
    time::SystemTime,
};

struct Installed {
    command: Vec<String>,
    dir: PathBuf,
    changed: Vec<Option<SystemTime>>,
}
struct Running {
    spec: Installed,
    child: Option<Child>,
}
#[derive(Default)]
pub struct Extensions {
    running: HashMap<String, Running>,
    pub errors: Vec<String>,
}
impl Drop for Running {
    fn drop(&mut self) {
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}
fn spec(v: &Value, dir: &Path, manifest: Option<&Path>, root: &Path) -> Result<Installed> {
    let mut command = v["command"]
        .as_array()
        .context("plugin.command")?
        .iter()
        .map(|x| x.as_str().map(str::to_string).context("command argument"))
        .collect::<Result<Vec<_>>>()?;
    anyhow::ensure!(!command.is_empty(), "Пустая команда");
    if command[0] == "python" && !dir.join("python.exe").is_file() {
        let bundled = root.join("runtime/python/python.exe");
        if let Some(python) = Some(bundled)
            .filter(|path| path.is_file())
            .or_else(|| {
                std::env::var_os("LOCALAPPDATA")
                    .map(|dir| PathBuf::from(dir).join("ai-mate-build/python/python.exe"))
                    .filter(|path| path.is_file())
            })
        {
            command[0] = python.to_string_lossy().into_owned();
        }
    }
    let changed = manifest
        .map(Path::to_owned)
        .into_iter()
        .chain(
            command
                .iter()
                .filter(|s| !s.starts_with('-'))
                .map(|s| dir.join(s)),
        )
        .map(|p| fs::metadata(p).ok().and_then(|m| m.modified().ok()))
        .collect();
    Ok(Installed {
        command,
        dir: dir.to_owned(),
        changed,
    })
}
// Both the UI and process manager use the same set of installable packages.
pub fn manifests(root: &Path) -> BTreeMap<String, Value> {
    let mut pending = BTreeMap::new();
    for entry in fs::read_dir(root.join("mods"))
        .into_iter()
        .flatten()
        .flatten()
    {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with(['.', '_']) || crate::plugins::BUILTINS[&name].is_object() {
            continue;
        }
        let Ok(v) = crate::project::read(&entry.path().join("plugin.json")) else {
            continue;
        };
        if v["enabled"] == false || !v["command"][0].is_string() {
            continue;
        }
        if v["command"][0] == "python"
            && v["command"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(Value::as_str)
                .any(|arg| arg.ends_with(".py") && !entry.path().join(arg).is_file())
        {
            continue;
        }
        pending.insert(name, v);
    }
    let mut found = BTreeMap::new();
    loop {
        let count = pending.len();
        pending.retain(|name, v| {
            let ready = v["requires"]
                .as_array()
                .into_iter()
                .flatten()
                .all(|dep| dep.as_str().is_some_and(|k| found.contains_key(k)));
            if ready {
                found.insert(name.clone(), v.clone());
            }
            !ready
        });
        if pending.len() == count {
            break;
        }
    }
    found
}

impl Extensions {
    pub fn running_names(&self) -> Vec<&str> {
        let mut names: Vec<_> = self
            .running
            .iter()
            .filter(|(_, r)| r.child.is_some())
            .map(|(k, _)| k.as_str())
            .collect();
        names.sort();
        names
    }
    pub fn sync(&mut self, root: &Path, session: &Path) {
        self.sync_with(root, session, &manifests(root));
    }

    pub fn sync_with(&mut self, root: &Path, session: &Path, manifests: &BTreeMap<String, Value>) {
        let mut specs = BTreeMap::new();
        let mut errors = vec![];
        for (name, manifest) in manifests {
            let folder = root.join("mods").join(&name);
            match spec(manifest, &folder, Some(&folder.join("plugin.json")), root) {
                Ok(s) => {
                    specs.insert(name.clone(), s);
                }
                Err(e) => errors.push(format!("{name}: {e}")),
            }
        }
        self.running.retain(|name, v| {
            specs.get(name).is_some_and(|s| {
                s.dir == v.spec.dir && s.command == v.spec.command && s.changed == v.spec.changed
            })
        });
        for (name, s) in specs {
            if let Some(existing) = self.running.get_mut(&name) {
                if let Some(c) = &mut existing.child {
                    if let Ok(Some(exit)) = c.try_wait() {
                        if !exit.success() {
                            errors.push(format!("{name}: {exit}"));
                        }
                        existing.child = None;
                    }
                }
                continue;
            }
            let exe = s.dir.join(&s.command[0]);
            let exe = if exe.is_file() {
                exe
            } else {
                PathBuf::from(&s.command[0])
            };
            let child = match Command::new(exe)
                .args(&s.command[1..])
                .current_dir(&s.dir)
                .env("AI_MATE_SESSION", session)
                .env("AI_MATE_PROJECT", root)
                .creation_flags(0x08000000)
                .spawn()
            {
                Ok(c) => Some(c),
                Err(e) => {
                    errors.push(format!("{name}: {e}"));
                    None
                }
            };
            self.running.insert(name, Running { spec: s, child });
        }
        for e in errors {
            if !self.errors.contains(&e) {
                self.errors.push(e);
            }
        }
        self.errors.truncate(100);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn discovery_follows_folders_and_requires() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let add = |name: &str, deps: &[&str]| {
            let folder = root.join("mods").join(name);
            fs::create_dir_all(&folder).unwrap();
            crate::project::save(
                &folder.join("plugin.json"),
                &serde_json::json!({
                    "scope":"scene","component":{"name":name},
                    "command":["dummy"], "requires":deps
                }),
            )
            .unwrap();
        };
        assert!(manifests(root).is_empty());
        add("standalone", &[]);
        add("addon", &["base"]);
        add("cycle1", &["cycle2"]);
        add("cycle2", &["cycle1"]);
        assert_eq!(manifests(root).len(), 1);
        add("base", &[]);
        assert_eq!(manifests(root).len(), 3);
        fs::rename(root.join("mods/base"), root.join("removed")).unwrap();
        let definitions = crate::plugins::definitions(root);
        assert!(definitions["base"].is_null() && definitions["addon"].is_null());
        assert_eq!(definitions["standalone"]["kind"], "mod");
    }
}
