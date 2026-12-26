use anyhow::{Context, Result, ensure};
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Quat, Vec3};
use serde_json::Value;
use std::{collections::HashMap, fs, path::Path, sync::Arc};

#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
pub struct Vertex {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    pub joints: [f32; 4],
    pub weights: [f32; 4],
    pub color: [f32; 4],
    pub arm_weight: f32,
}
pub struct Part {
    pub morphs: Vec<Vec<[f32; 3]>>,
    pub node: usize,
    pub skin: Option<usize>,
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    pub texture: Option<usize>,
    pub factor: [f32; 4],
    pub cutoff: f32,
    pub unlit: bool,
    pub shade: Option<[f32; 3]>,
}
#[derive(Clone, Copy, Debug)]
pub struct Transform {
    pub p: Vec3,
    pub q: Quat,
    pub s: Vec3,
}
impl Transform {
    pub fn matrix(self) -> Mat4 {
        Mat4::from_scale_rotation_translation(self.s, self.q, self.p)
    }
}
pub struct Rig {
    pub base: Vec<Transform>,
    pub parents: Vec<Option<usize>>,
    pub order: Vec<usize>,
    pub names: HashMap<String, usize>,
    pub human: HashMap<String, usize>,
    pub vrm0: bool,
    pub rest: Vec<Mat4>,
}
impl Rig {
    pub fn worlds(&self, pose: &[Transform]) -> Vec<Mat4> {
        let mut out = vec![Mat4::IDENTITY; pose.len()];
        for &i in &self.order {
            out[i] = self.parents[i].map_or(Mat4::IDENTITY, |p| out[p]) * pose[i].matrix();
        }
        out
    }
    pub fn normalized_rotation(&self, i: usize, q: Quat) -> Quat {
        let parent = self.parents[i].map_or(Quat::IDENTITY, |p| {
            self.rest[p].to_scale_rotation_translation().1
        });
        parent.inverse() * q * parent * self.base[i].q
    }
}
pub struct Avatar {
    pub crown_height: f32,
    pub springs: Vec<crate::secondary::Spring>,
    pub expressions: crate::secondary::Expressions,
    pub rig: Rig,
    pub parts: Vec<Part>,
    pub skins: Vec<Vec<(usize, Mat4)>>,
    pub images: Vec<image::RgbaImage>,
    pub static_bounds: Option<(Vec3, Vec3)>,
}
pub fn is_model(path: impl AsRef<Path>) -> bool {
    let path = path.as_ref();
    is_obj(path)
        || path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("vrm"))
}

pub fn is_obj(path: impl AsRef<Path>) -> bool {
    path.as_ref()
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("obj"))
}

fn load_obj(path: &Path) -> Result<Arc<Avatar>> {
    let scene = ufbx::load_file(
        path.to_str().context("Некорректный путь OBJ")?,
        ufbx::LoadOpts {
            file_format: ufbx::FileFormat::Obj,
            generate_missing_normals: true,
            load_external_files: true,
            ignore_missing_external_files: true,
            ..Default::default()
        },
    )
    .map_err(|e| anyhow::anyhow!("{e:?}"))?;

    let mut parts = Vec::new();
    let mut images = Vec::new();
    let mut textures = HashMap::new();
    let mut triangles = Vec::new();
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = -min;
    for mesh in &scene.meshes {
        for material_part in &mesh.material_parts {
            if material_part.num_triangles == 0 {
                continue;
            }
            let mut indices = Vec::with_capacity(material_part.num_triangles * 3);
            let mut vertices = Vec::new();
            let mut corners = HashMap::new();
            for &face in &material_part.face_indices {
                let count =
                    ufbx::triangulate_face_vec(&mut triangles, mesh, mesh.faces[face as usize]);
                for &corner in &triangles[..count as usize * 3] {
                    let idx = *corners.entry(corner).or_insert_with(|| {
                        let corner = corner as usize;
                        let point = mesh.vertex_position[corner];
                        let pos = Vec3::new(point.x as f32, point.y as f32, point.z as f32);
                        min = min.min(pos);
                        max = max.max(pos);
                        let normal = mesh.vertex_normal[corner];
                        let uv = mesh.vertex_uv.exists.then(|| mesh.vertex_uv[corner]);
                        let idx = vertices.len() as u32;
                        vertices.push(Vertex {
                            pos: pos.to_array(),
                            normal: [normal.x as f32, normal.y as f32, normal.z as f32],
                            uv: uv.map_or([0.; 2], |uv| [uv.x as f32, 1. - uv.y as f32]),
                            joints: [0.; 4],
                            weights: [0.; 4],
                            color: [1.; 4],
                            arm_weight: 0.,
                        });
                        idx
                    });
                    indices.push(idx);
                }
            }
            if indices.is_empty() {
                continue;
            }
            let diffuse = ((material_part.index as usize) < mesh.materials.len()).then(|| {
                &mesh.materials[material_part.index as usize]
                    .fbx
                    .diffuse_color
            });
            let factor = diffuse.filter(|map| map.has_value).map_or([1.; 4], |map| {
                let c = map.value_vec4;
                [c.x as f32, c.y as f32, c.z as f32, 1.]
            });
            let texture = diffuse
                .and_then(|map| map.texture.as_ref())
                .and_then(|tex| {
                    *textures.entry(tex.file_index).or_insert_with(|| {
                        let image = image::ImageReader::open(tex.filename.as_ref())
                            .ok()?
                            .decode()
                            .ok()?;
                        let idx = images.len();
                        images.push(image.into_rgba8());
                        Some(idx)
                    })
                });
            parts.push(Part {
                morphs: vec![],
                node: 0,
                skin: None,
                vertices,
                indices,
                texture,
                factor,
                cutoff: 0.,
                unlit: false,
                shade: None,
            });
        }
    }
    ensure!(!parts.is_empty(), "В OBJ нет полигонов");
    ensure!(
        min.is_finite() && max.is_finite(),
        "Неверные координаты OBJ"
    );
    Ok(Arc::new(Avatar {
        crown_height: 0.,
        springs: vec![],
        expressions: Default::default(),
        rig: Rig {
            base: vec![Transform {
                p: Vec3::ZERO,
                q: Quat::IDENTITY,
                s: Vec3::ONE,
            }],
            parents: vec![None],
            order: vec![0],
            names: HashMap::new(),
            human: HashMap::new(),
            vrm0: false,
            rest: vec![Mat4::IDENTITY],
        },
        parts,
        skins: vec![],
        images,
        static_bounds: Some((min, max)),
    }))
}

pub fn load(path: &Path) -> Result<Arc<Avatar>> {
    if is_obj(path) {
        return load_obj(path);
    }
    let bytes = fs::read(path)?;
    let asset = gltf::Gltf::from_slice_without_validation(&bytes)?;
    let blob = asset.blob.as_deref().context("Требуется бинарный VRM")?;
    let header = gltf::binary::Glb::from_slice(&bytes)?;
    let json: Value = serde_json::from_slice(&header.json)?;
    let ext = &json["extensions"];
    let vrm0 = ext["VRM"].is_object();
    ensure!(vrm0 || ext["VRMC_vrm"].is_object(), "Нет метаданных VRM");
    let mut human = HashMap::new();
    if let Some(bones) = ext["VRM"]["humanoid"]["humanBones"].as_array() {
        for b in bones {
            if let (Some(k), Some(i)) = (b["bone"].as_str(), b["node"].as_u64()) {
                human.insert(k.to_owned(), i as usize);
            }
        }
    }
    if let Some(bones) = ext["VRMC_vrm"]["humanoid"]["humanBones"].as_object() {
        for (k, b) in bones {
            if let Some(i) = b["node"].as_u64() {
                human.insert(k.clone(), i as usize);
            }
        }
    }
    let mut names = HashMap::new();
    let mut base = vec![];
    let mut parents = vec![None; asset.nodes().len()];
    for node in asset.nodes() {
        let (p, q, s) = node.transform().decomposed();
        base.push(Transform {
            p: p.into(),
            q: Quat::from_array(q),
            s: s.into(),
        });
        if let Some(n) = node.name() {
            names.insert(n.to_string(), node.index());
            names
                .entry(n.replace(['.', '[', ']', ':'], ""))
                .or_insert(node.index());
        }
        for c in node.children() {
            parents[c.index()] = Some(node.index());
        }
    }
    let mut order = vec![];
    let mut pending: Vec<_> = asset
        .nodes()
        .filter(|n| parents[n.index()].is_none())
        .collect();
    while let Some(n) = pending.pop() {
        order.push(n.index());
        pending.extend(n.children());
    }
    ensure!(
        order.len() == base.len() && human.values().all(|i| *i < base.len()),
        "Неверный скелет"
    );
    let mut rig = Rig {
        base,
        parents,
        order,
        names,
        human,
        vrm0,
        rest: vec![],
    };
    rig.rest = rig.worlds(&rig.base);
    let mut arm_nodes = vec![false; rig.base.len()];
    for name in ["leftUpperArm", "rightUpperArm"] {
        if let Some(&node) = rig.human.get(name) {
            arm_nodes[node] = true;
        }
    }
    for &node in &rig.order {
        if let Some(parent) = rig.parents[node] {
            arm_nodes[node] |= arm_nodes[parent];
        }
    }
    let data = |b: gltf::Buffer<'_>| (b.index() == 0).then_some(blob);
    let mut skins: Vec<Vec<(usize, Mat4)>> = vec![];
    for skin in asset.skins() {
        let joints: Vec<_> = skin.joints().map(|n| n.index()).collect();
        let inverse: Vec<_> = skin
            .reader(data)
            .read_inverse_bind_matrices()
            .map(|it| it.map(|m| Mat4::from_cols_array_2d(&m)).collect())
            .unwrap_or_else(|| vec![Mat4::IDENTITY; joints.len()]);
        ensure!(joints.len() == inverse.len(), "inverseBindMatrices");
        skins.push(joints.into_iter().zip(inverse).collect());
    }
    let mut images = vec![];
    for img in asset.images() {
        let gltf::image::Source::View { view, .. } = img.source() else {
            anyhow::bail!("Внешняя текстура VRM")
        };
        let start = view.offset();
        let encoded = blob
            .get(start..start.checked_add(view.length()).context("texture length")?)
            .context("texture view")?;
        images.push(image::load_from_memory(encoded)?.into_rgba8());
    }
    let mut parts = vec![];
    for n in asset.nodes() {
        let Some(mesh) = n.mesh() else { continue };
        for p in mesh.primitives() {
            if p.mode() != gltf::mesh::Mode::Triangles {
                continue;
            }
            let r = p.reader(data);
            let vertices = r
                .read_positions()
                .context("POSITION")?
                .map(|pos| Vertex {
                    pos,
                    normal: [0., 0., 1.],
                    uv: [0.; 2],
                    joints: [0.; 4],
                    weights: [0.; 4],
                    color: [1.; 4],
                    arm_weight: 0.,
                })
                .collect::<Vec<_>>();
            let mut vertices = vertices;
            if let Some(it) = r.read_normals() {
                for (v, k) in vertices.iter_mut().zip(it) {
                    v.normal = k;
                }
            }
            let mat = p.material();
            let pbr = mat.pbr_metallic_roughness();
            let base_texture = pbr.base_color_texture().or_else(|| mat.emissive_texture());
            let texture_index = base_texture
                .as_ref()
                .map(gltf::texture::Info::tex_coord)
                .unwrap_or(0);
            if let Some(it) = r.read_tex_coords(texture_index) {
                for (v, k) in vertices.iter_mut().zip(it.into_f32()) {
                    v.uv = k;
                }
            }
            if let Some(it) = r.read_colors(0) {
                for (v, k) in vertices.iter_mut().zip(it.into_rgba_f32()) {
                    v.color = k;
                }
            }
            if let Some(it) = r.read_joints(0) {
                for (v, k) in vertices.iter_mut().zip(it.into_u16()) {
                    v.joints = k.map(f32::from);
                }
            }
            if let Some(it) = r.read_weights(0) {
                for (v, k) in vertices.iter_mut().zip(it.into_f32()) {
                    v.weights = k;
                }
            }
            let skin = n.skin().map(|s| s.index());
            if let Some(skin) = skin {
                for v in &mut vertices {
                    v.arm_weight = v
                        .joints
                        .iter()
                        .zip(v.weights)
                        .filter_map(|(&joint, weight)| {
                            let &(node, _) = skins[skin].get(joint as usize)?;
                            arm_nodes[node].then_some(weight)
                        })
                        .sum();
                }
            } else if arm_nodes[n.index()] {
                for v in &mut vertices {
                    v.arm_weight = 1.;
                }
            }
            let material = mat
                .index()
                .map(|index| &json["materials"][index])
                .unwrap_or(&Value::Null);
            let texture_info = if material["pbrMetallicRoughness"]["baseColorTexture"].is_object() {
                &material["pbrMetallicRoughness"]["baseColorTexture"]
            } else {
                &material["emissiveTexture"]
            };
            let transform = &texture_info["extensions"]["KHR_texture_transform"];
            if transform.is_object() {
                let offset = serde_json::from_value::<glam::Vec2>(transform["offset"].clone())
                    .unwrap_or_default();
                let scale = serde_json::from_value::<glam::Vec2>(transform["scale"].clone())
                    .unwrap_or(glam::Vec2::ONE);
                let rotation =
                    glam::Mat2::from_angle(transform["rotation"].as_f64().unwrap_or(0.) as f32);
                for vertex in &mut vertices {
                    vertex.uv = (offset + rotation * (scale * glam::Vec2::from(vertex.uv))).into();
                }
            }
            let factor = pbr.base_color_factor();
            let emissive = mat.emissive_factor();
            let indices: Vec<u32> = r
                .read_indices()
                .map(|it| it.into_u32().collect())
                .unwrap_or_else(|| (0..vertices.len() as u32).collect());
            ensure!(
                indices
                    .iter()
                    .all(|index| (*index as usize) < vertices.len()),
                "Некорректный индекс вершины"
            );
            let shade = serde_json::from_value(
                material["extensions"]["VRMC_materials_mtoon"]["shadeColorFactor"].clone(),
            )
            .ok()
            .or_else(|| {
                let value = &ext["VRM"]["materialProperties"][mat.index()?];
                if value["shader"].as_str()? != "VRM/MToon" {
                    return None;
                }
                let [r, g, b, _]: [f32; 4] =
                    serde_json::from_value(value["vectorProperties"]["_ShadeColor"].clone())
                        .ok()?;
                Some([r, g, b])
            });
            let morphs = r
                .read_morph_targets()
                .map(|(pos, _, _)| pos.map(Iterator::collect).unwrap_or_default())
                .collect();
            parts.push(Part {
                morphs,
                node: n.index(),
                skin,
                vertices,
                indices,
                texture: base_texture.map(|v| v.texture().source().index()),
                unlit: material["extensions"]["KHR_materials_unlit"].is_object(),
                shade,
                factor: [
                    factor[0].max(emissive[0]),
                    factor[1].max(emissive[1]),
                    factor[2].max(emissive[2]),
                    factor[3],
                ],
                cutoff: if mat.alpha_mode() == gltf::material::AlphaMode::Mask {
                    mat.alpha_cutoff().unwrap_or(0.5)
                } else {
                    0.01
                },
            });
        }
    }
    ensure!(!parts.is_empty(), "Нет полигонов");
    let springs = crate::secondary::springs(ext, &rig);
    let mut expressions =
        crate::secondary::expressions(ext, json["nodes"].as_array().context("nodes")?);
    // Expose raw morph names when the exporter omitted VRM expression bindings.
    let mut raw = crate::secondary::Expressions::new();
    for (node, n) in json["nodes"].as_array().unwrap().iter().enumerate() {
        let Some(mesh) = n["mesh"].as_u64() else {
            continue;
        };
        let names = &json["meshes"][mesh as usize]["extras"]["targetNames"];
        for (index, name) in names.as_array().into_iter().flatten().enumerate() {
            if let Some(name) = name.as_str() {
                raw.entry(name.to_owned())
                    .or_default()
                    .push((node, index, 1.));
            }
        }
    }
    for (name, binds) in raw {
        expressions.entry(name).or_insert(binds);
    }
    // Estimate the crown once from head-weighted vertices, ignoring stray tips.
    let mut heights = Vec::new();
    if let Some(&head) = rig.human.get("head") {
        for part in &parts {
            let Some(skin) = part.skin.map(|i| &skins[i]) else {
                continue;
            };
            let Some(j) = skin.iter().position(|s| s.0 == head) else {
                continue;
            };
            let bind = rig.rest[head] * skin[j].1;
            for v in &part.vertices {
                if v.joints
                    .iter()
                    .zip(v.weights)
                    .any(|(&i, w)| i as usize == j && w > 0.5)
                {
                    heights.push(bind.transform_point3(v.pos.into()).y - rig.rest[head].w_axis.y);
                }
            }
        }
    }
    let index = heights.len() * 99 / 100;
    let crown_height = if heights.is_empty() {
        0.2
    } else {
        heights
            .select_nth_unstable_by(index, f32::total_cmp)
            .1
            .max(0.05)
    };
    Ok(Arc::new(Avatar {
        crown_height,
        springs,
        expressions,
        rig,
        parts,
        images,
        skins,
        static_bounds: None,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn obj_loads_with_or_without_its_material_library() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let obj = dir.path().join("shape.OBJ");
        let mtl = dir.path().join("shape material.mtl");
        fs::write(
            &obj,
            "mtllib shape material.mtl\n\
             v 0 0 0\nv 2 0 0\nv 2 1 0\nv 0 1 0\n\
             vt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\n\
             usemtl sample\nf -4/1 -3/2 -2/3 -1/4\n",
        )?;
        let plain = load(&obj)?;
        assert_eq!(plain.parts[0].indices.len(), 6);
        assert_eq!(plain.parts[0].texture, None);
        assert_eq!(
            plain.static_bounds,
            Some((Vec3::ZERO, Vec3::new(2., 1., 0.)))
        );
        assert!(
            plain.parts[0]
                .vertices
                .iter()
                .all(|v| v.normal == [0., 0., 1.])
        );

        fs::write(
            mtl,
            "newmtl sample\nKd 1 0.5 0.25\nmap_Kd sample image.png\n",
        )?;
        image::RgbaImage::from_pixel(1, 1, image::Rgba([255, 0, 0, 255]))
            .save(dir.path().join("sample image.png"))?;
        let textured = load(&obj)?;
        assert_eq!(textured.parts[0].texture, Some(0));
        assert_eq!(textured.parts[0].factor, [1., 0.5, 0.25, 1.]);
        Ok(())
    }
}
