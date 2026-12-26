use glam::{Mat4, Quat, Vec2, Vec3};
use image::RgbaImage;
use std::collections::HashMap;

const W: u32 = 300;
const H: u32 = 400;

pub fn load_pixels(file: &str) -> Option<RgbaImage> {
    let root = crate::avatar::root()
        .ok()?
        .join("assets")
        .canonicalize()
        .ok()?;
    let path = root.join(file).canonicalize().ok()?;
    if !path.starts_with(root) || path.metadata().ok()?.len() > 256 * 1024 * 1024 {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    let pixels = std::panic::catch_unwind(|| render(&bytes)).ok()??;
    Some(pixels)
}

// Pose a private copy of the skeleton. Convert camera-relative rotations into
// the parent frame so rigs with different local bone axes use the same poses.
fn skeleton(doc: &gltf::Document, ext: &serde_json::Value) -> Option<(Vec<Mat4>, Mat4)> {
    let legacy = ext["VRM"].is_object();
    let mut bones = HashMap::new();
    if legacy {
        for b in ext["VRM"]["humanoid"]["humanBones"].as_array()? {
            bones.insert(b["bone"].as_str()?, b["node"].as_u64()? as usize);
        }
    } else {
        for (k, b) in ext["VRMC_vrm"]["humanoid"]["humanBones"].as_object()? {
            bones.insert(k.as_str(), b["node"].as_u64()? as usize);
        }
    }
    let mut local = Vec::new();
    let mut parent = vec![None; doc.nodes().len()];
    for node in doc.nodes() {
        local.push(Mat4::from_cols_array_2d(&node.transform().matrix()));
        for child in node.children() {
            parent[child.index()] = Some(node.index())
        }
    }
    let mut order: Vec<_> = doc
        .nodes()
        .filter(|n| parent[n.index()].is_none())
        .collect();
    let mut world = vec![Mat4::IDENTITY; local.len()];
    let mut i = 0;
    while i < order.len() {
        let n = order[i].index();
        world[n] = parent[n].map_or(Mat4::IDENTITY, |p| world[p]) * local[n];
        let children = order[i].children().collect::<Vec<_>>();
        order.extend(children);
        i += 1;
    }
    let head = *bones.get("head")?;
    let hips = *bones.get("hips")?;
    let center = world[head].w_axis.truncate();
    let height = center.y - world[hips].w_axis.y;
    if height <= 0.0 {
        return None;
    }
    let facing = if legacy { -1.0 } else { 1.0 };
    let side = if rand::random() { 1.0 } else { -1.0 };
    let tilt = rand::random_range(0.07..0.23) * side;
    let mut rotate = |name: &str, q: Quat| {
        if let Some(&j) = bones.get(name) {
            let base = parent[j].map_or(Quat::IDENTITY, |p| {
                world[p].to_scale_rotation_translation().1
            });
            let (_, _, pos) = local[j].to_scale_rotation_translation();
            let turn = Mat4::from_quat(base.inverse() * q * base);
            local[j] = Mat4::from_translation(pos) * turn * Mat4::from_translation(-pos) * local[j];
        }
    };
    rotate(
        "head",
        Quat::from_rotation_z(tilt * facing) * Quat::from_rotation_y(-tilt),
    );
    rotate("spine", Quat::from_rotation_y(tilt));
    let pose = rand::random_range(0..4);
    for (arm, sign) in [("left", 1.0), ("right", -1.0)] {
        let (down, bend, forward) = match (pose, side == sign) {
            (0, true) => (0.96, 2.48, 0.58),
            (1, true) => (1.48, -2.35, 0.69),
            (2, _) => (1.24, 2.64, 0.68),
            (_, true) => (0.87, -1.34, 0.54),
            _ => (1.32, -0.36, 0.2),
        };
        rotate(
            &format!("{arm}UpperArm"),
            Quat::from_rotation_z(-sign * facing * down),
        );
        rotate(
            &format!("{arm}LowerArm"),
            Quat::from_rotation_z(sign * facing * bend) * Quat::from_rotation_y(-sign * forward),
        );
    }
    let view = Mat4::from_rotation_y(if legacy { std::f32::consts::PI } else { 0.0 } + tilt);
    for node in order {
        let n = node.index();
        world[n] = parent[n].map_or(view, |p| world[p]) * local[n];
    }
    let focus = world[head].w_axis.truncate();
    let scale = H as f32 / (height * 2.0);
    let proj = Mat4::from_translation(Vec3::new(W as f32 * 0.5, H as f32 * 0.50, 0.0))
        * Mat4::from_scale(Vec3::new(scale, -scale, scale))
        * Mat4::from_translation(-focus);
    Some((world, proj))
}

fn render(bytes: &[u8]) -> Option<RgbaImage> {
    let glb = gltf::Glb::from_slice(bytes).ok()?;
    let meta: serde_json::Value = serde_json::from_slice(&glb.json).ok()?;
    let doc = gltf::Gltf::from_slice_without_validation(bytes)
        .ok()?
        .document;
    let bin = glb.bin.as_deref()?;
    let (world, proj) = skeleton(&doc, &meta["extensions"])?;
    let mut canvas = RgbaImage::new(W, H);
    let mut depth = vec![f32::NEG_INFINITY; (W * H) as usize];
    let mut textures = HashMap::new();
    for node in doc.nodes() {
        let Some(mesh) = node.mesh() else { continue };
        let mut joints = Vec::new();
        if let Some(skin) = node.skin() {
            let mut inv = skin.reader(|_| Some(bin)).read_inverse_bind_matrices();
            for j in skin.joints() {
                let bind = inv
                    .as_mut()
                    .and_then(|it| it.next())
                    .map(|m| Mat4::from_cols_array_2d(&m))
                    .unwrap_or(Mat4::IDENTITY);
                joints.push(world[j.index()] * bind);
            }
        }
        for part in mesh.primitives() {
            let reader = part.reader(|_| Some(bin));
            let mut uv = reader.read_tex_coords(0).map(|v| v.into_f32());
            let mut ids = reader.read_joints(0).map(|v| v.into_u16());
            let mut weights = reader.read_weights(0).map(|v| v.into_f32());
            let mut vertices = Vec::new();
            for p in reader.read_positions()? {
                let p = Vec3::from_array(p);
                let pos = if let (Some(idx), Some(w)) = (
                    ids.as_mut().and_then(|v| v.next()),
                    weights.as_mut().and_then(|v| v.next()),
                ) {
                    let mut sum = Vec3::ZERO;
                    for k in 0..4 {
                        if w[k] > 0.0 {
                            sum += joints.get(idx[k] as usize)?.transform_point3(p) * w[k]
                        }
                    }
                    sum
                } else {
                    world[node.index()].transform_point3(p)
                };
                vertices.push((
                    proj.transform_point3(pos),
                    Vec2::from_array(uv.as_mut().and_then(|v| v.next()).unwrap_or_default()),
                ));
            }
            let mat = part.material().pbr_metallic_roughness();
            let mut factor = mat.base_color_factor();
            for (f, light) in factor.iter_mut().zip(part.material().emissive_factor()) {
                *f = f.max(light)
            }
            let tex = if let Some(info) = mat
                .base_color_texture()
                .or_else(|| part.material().emissive_texture())
            {
                let source = info.texture().source();
                if let gltf::image::Source::View { view, .. } = source.source() {
                    let data = bin.get(view.offset()..view.offset().checked_add(view.length())?)?;
                    textures
                        .entry(source.index())
                        .or_insert_with(|| {
                            image::load_from_memory(data).ok().map(|im| im.into_rgba8())
                        })
                        .as_ref()
                } else {
                    None
                }
            } else {
                None
            };
            let indices: Vec<_> = reader
                .read_indices()
                .map(|it| it.into_u32().collect())
                .unwrap_or_else(|| (0..vertices.len() as u32).collect());
            for tri in indices.chunks_exact(3) {
                let [(a, u), (b, v), (c, w)] = [
                    vertices[tri[0] as usize],
                    vertices[tri[1] as usize],
                    vertices[tri[2] as usize],
                ];
                let ab = (b - a).truncate();
                let ac = (c - a).truncate();
                let area = ab.perp_dot(ac);
                if area.abs() < 0.0001 {
                    continue;
                }
                let lo = a.min(b).min(c);
                let hi = a.max(b).max(c);
                for y in lo.y as u32..(hi.y.ceil() as u32).min(H) {
                    for x in lo.x as u32..(hi.x.ceil() as u32).min(W) {
                        let p = Vec2::new(x as f32 + 0.5, y as f32 + 0.5) - a.truncate();
                        let j = p.perp_dot(ac) / area;
                        let k = ab.perp_dot(p) / area;
                        let i = 1.0 - j - k;
                        if i < 0.0 || j < 0.0 || k < 0.0 {
                            continue;
                        }
                        let z = a.z * i + b.z * j + c.z * k;
                        let d = &mut depth[(y * W + x) as usize];
                        if z < *d {
                            continue;
                        }
                        let mut pixel = image::Rgba([255; 4]);
                        if let Some(img) = tex {
                            let t = u * i + v * j + w * k;
                            pixel = *img.get_pixel(
                                (t.x.rem_euclid(1.0) * img.width() as f32) as u32 % img.width(),
                                (t.y.rem_euclid(1.0) * img.height() as f32) as u32 % img.height(),
                            );
                        }
                        for (ch, f) in pixel.0.iter_mut().zip(factor) {
                            *ch = (*ch as f32 * f.sqrt()) as u8
                        }
                        if pixel[3] < 100 {
                            continue;
                        }
                        pixel[3] = 255;
                        *d = z;
                        canvas.put_pixel(x, y, pixel);
                    }
                }
            }
        }
    }
    // Leave space above ears and accessories while keeping the waist at the bottom.
    let top = canvas.rows().position(|mut row| row.any(|p| p[3] > 0))? as u32;
    let y = top.saturating_sub(11).min(H / 2);
    let h = H - y;
    let w = h * 3 / 4;
    let crop = image::imageops::crop_imm(&canvas, (W - w) / 2, y, w, h);
    Some(image::imageops::resize(
        &*crop,
        270,
        360,
        image::imageops::FilterType::Triangle,
    ))
}
