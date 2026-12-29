use super::*;
use std::io::Read;

// Older overlay versions accept any name in expression.set. Match the names
// actually registered by the VRM loader before asking it to render a reaction.
fn candidates(emotion: &str) -> &'static [&'static str] {
    match emotion {
        "happy" | "joy" | "smile" => {
            &["happy", "joy", "Fcl_ALL_Joy", "kuchi_smile", "smile", "fun"]
        }
        "sad" | "sorrow" => &["sad", "sorrow", "Fcl_ALL_Sorrow", "mayu_sad"],
        "angry" => &["angry", "Fcl_ALL_Angry", "kuchi_angry", "mayu_angry"],
        "surprised" | "surprise" => &["surprised", "surprise", "Fcl_ALL_Surprised"],
        "relaxed" | "fun" => &["relaxed", "fun", "Fcl_ALL_Fun"],
        _ => &[],
    }
}
fn resolve<'a>(doc: &'a Value, emotion: &str) -> Option<&'a str> {
    let ext = &doc["extensions"];
    let mut names = vec![];
    for group in ["preset", "custom"] {
        if let Some(map) = ext["VRMC_vrm"]["expressions"][group].as_object() {
            for (name, value) in map {
                if value["morphTargetBinds"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|b| {
                        b["node"].is_u64()
                            && b["index"].is_u64()
                            && b["weight"].as_f64().unwrap_or(1.) > 0.
                    })
                {
                    names.push(name.as_str());
                }
            }
        }
    }
    for expr in ext["VRM"]["blendShapeMaster"]["blendShapeGroups"]
        .as_array()
        .into_iter()
        .flatten()
    {
        if !expr["binds"].as_array().into_iter().flatten().any(|b| {
            b["mesh"].is_u64() && b["index"].is_u64() && b["weight"].as_f64().unwrap_or(100.) > 0.
        }) {
            continue;
        }
        if let Some(name) = expr["presetName"]
            .as_str()
            .filter(|n| *n != "unknown")
            .or(expr["name"].as_str())
        {
            names.push(name);
        }
    }
    for mesh in doc["meshes"].as_array().into_iter().flatten() {
        names.extend(
            mesh["extras"]["targetNames"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str),
        );
    }
    candidates(emotion).iter().find_map(|wanted| {
        names
            .iter()
            .copied()
            .find(|n| n.eq_ignore_ascii_case(wanted))
    })
}

fn metadata(file: &str) -> Option<Value> {
    let base = root().ok()?.join("assets").canonicalize().ok()?;
    let path = base.join(file).canonicalize().ok()?;
    if !path.starts_with(&base) {
        return None;
    }
    let mut f = std::fs::File::open(path).ok()?;
    let mut header = [0u8; 20];
    f.read_exact(&mut header).ok()?;
    if &header[..4] != b"glTF" || &header[16..] != b"JSON" {
        return None;
    }
    let len = u32::from_le_bytes(header[12..16].try_into().ok()?) as usize;
    if len > 32 * 1024 * 1024 {
        return None;
    }
    let mut bytes = vec![0; len];
    f.read_exact(&mut bytes).ok()?;
    serde_json::from_slice(&bytes).ok()
}

pub(super) fn show(scene: &Scene, emotion: &str, duration: u64) -> Result<String, String> {
    let current = session()?;
    if identity(&current)? != scene.session {
        return Err("Сеанс персонажа изменился".into());
    }
    let snapshot = request(&current, "scene.get", json!({}))?;
    let actor = snapshot["objects"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|a| a["id"] == scene.id && a["visible"] != false && a["file"] == scene.file)
        .ok_or("Персонаж скрыт или модель изменилась")?;
    let doc = metadata(actor["file"].as_str().unwrap_or_default())
        .ok_or("Не удалось прочитать выражения лица VRM")?;
    let name = resolve(&doc, &emotion.to_ascii_lowercase())
        .ok_or_else(|| format!("У модели {} нет выражения {emotion}", scene.name))?;
    let set = |weight: f64| {
        request(
            &current,
            "expression.set",
            json!({"id":scene.id,"name":name,"weight":weight}),
        )
    };
    set(1.)?;
    std::thread::sleep(Duration::from_millis(duration));
    set(0.)?;
    Ok(format!("Воспроизведено выражение {name}"))
}

#[test]
fn old_new_and_raw_expression_names() {
    let legacy = json!({"extensions":{"VRM":{"blendShapeMaster":{"blendShapeGroups":[
        {"presetName":"happy","binds":[]},{"presetName":"joy","binds":[{"mesh":0,"index":1,"weight":100}]},
        {"presetName":"sorrow","binds":[{"mesh":0,"index":2}]}]}}}});
    assert_eq!(resolve(&legacy, "happy"), Some("joy"));
    assert_eq!(resolve(&legacy, "sad"), Some("sorrow"));
    assert_eq!(resolve(&legacy, "surprised"), None);
    let modern = json!({"extensions":{"VRMC_vrm":{"expressions":{"preset":{"happy":{"morphTargetBinds":[{"node":1,"index":2}]}}}}}});
    assert_eq!(resolve(&modern, "happy"), Some("happy"));
    let raw = json!({"meshes":[{"extras":{"targetNames":["Smile","surprise"]}}]});
    assert_eq!(resolve(&raw, "happy"), Some("Smile"));
    assert_eq!(resolve(&raw, "surprised"), Some("surprise"));
    assert_eq!(resolve(&raw, "unknown"), None);
}
