use crate::avatar::{Avatar, Vertex};
use anyhow::{Result, bail};
use eframe::{
    egui, egui_glow,
    glow::{self, HasContext},
};
use glam::Mat4;
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashMap},
    mem::size_of,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

#[derive(Clone)]
pub struct Draw {
    pub expressions: HashMap<String, f32>,
    pub id: String,
    pub avatar: Arc<Avatar>,
    pub model: Mat4,
    pub pose: Arc<Vec<Mat4>>,
    pub tint: [f32; 4],
    pub arm_occlusion: Option<[f32; 4]>,
}
#[derive(Clone, Copy, Hash, PartialEq, Eq)]
pub enum View {
    Overlay,
    Scene,
    Preview,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Antialiasing {
    Off,
    #[default]
    Msaa2x,
    Msaa4x,
    Msaa8x,
}
impl Antialiasing {
    pub const LEVELS: [Self; 4] = [Self::Off, Self::Msaa2x, Self::Msaa4x, Self::Msaa8x];

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Выкл.",
            Self::Msaa2x => "MSAA 2× · низкое",
            Self::Msaa4x => "MSAA 4× · высокое",
            Self::Msaa8x => "MSAA 8× · максимальное",
        }
    }

    fn samples(self) -> i32 {
        match self {
            Self::Off => 0,
            Self::Msaa2x => 2,
            Self::Msaa4x => 4,
            Self::Msaa8x => 8,
        }
    }
}
pub struct Pick {
    pub pixel: (i32, i32),
    pub result: Arc<AtomicUsize>,
    pub immediate: bool,
}
pub struct ViewOptions {
    pub present: bool,
    pub vhs: Option<[f32; 5]>,
    pub view: View,
    pub grid: bool,
    pub pick: Option<Pick>,
    pub selected: Option<usize>,
    pub lights: Option<Vec<crate::project::Light>>,
}
struct Buffer {
    morph: Vec<f32>,
    vbo: glow::Buffer,
    ibo: glow::Buffer,
}
fn skin_aliases(skins: &[Vec<(usize, Mat4)>]) -> Vec<usize> {
    skins.iter().enumerate().map(|(i, skin)| {
        skins[..i].iter().position(|other| other == skin).unwrap_or(i)
    }).collect()
}

#[test]
fn skin_sharing_requires_matching_joints_and_bind_matrices() {
    let a = vec![(3, Mat4::IDENTITY)];
    let skins = [a.clone(), vec![(4, Mat4::IDENTITY)], vec![(3, Mat4::ZERO)], a];
    assert_eq!(skin_aliases(&skins), [0, 1, 2, 0]);
}

struct Gpu {
    skin_aliases: Vec<usize>,
    preview_mips: bool,
    buffers: Vec<Buffer>,
    textures: Vec<glow::Texture>,
    _source: Arc<Avatar>,
}
#[derive(Clone, Copy)]
struct PendingPick(glow::Fence);
// The fence is an opaque GL handle. Only the paint callback accesses it, with
// eframe's single GL context bound to the current viewport.
unsafe impl Send for PendingPick {}

struct Target {
    framebuffer: glow::Framebuffer,
    pick_buffer: glow::Buffer,
    pick_fence: Option<PendingPick>,
    ids: glow::Texture,
    color: glow::Texture,
    depth: glow::Renderbuffer,
    msaa: Option<Multisample>,
    msaa_request: (i32, i32, i32),
    w: i32,
    h: i32,
}
struct Multisample {
    framebuffer: glow::Framebuffer,
    buffers: Vec<glow::Renderbuffer>,
}
impl Multisample {
    fn allocate(gl: &glow::Context, w: i32, h: i32, samples: i32) -> Option<Self> {
        unsafe {
            let mut target = Self {
                framebuffer: gl.create_framebuffer().ok()?,
                buffers: Vec::with_capacity(3),
            };
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(target.framebuffer));
            for (attachment, format) in [
                (glow::COLOR_ATTACHMENT0, glow::RGBA8),
                (glow::COLOR_ATTACHMENT1, glow::R32UI),
                (glow::DEPTH_ATTACHMENT, glow::DEPTH_COMPONENT24),
            ] {
                let Ok(buffer) = gl.create_renderbuffer() else {
                    target.delete(gl);
                    return None;
                };
                target.buffers.push(buffer);
                gl.bind_renderbuffer(glow::RENDERBUFFER, Some(buffer));
                gl.renderbuffer_storage_multisample(glow::RENDERBUFFER, samples, format, w, h);
                gl.framebuffer_renderbuffer(
                    glow::FRAMEBUFFER,
                    attachment,
                    glow::RENDERBUFFER,
                    Some(buffer),
                );
            }
            if gl.check_framebuffer_status(glow::FRAMEBUFFER) != glow::FRAMEBUFFER_COMPLETE {
                target.delete(gl);
                return None;
            }
            Some(target)
        }
    }

    fn delete(self, gl: &glow::Context) {
        unsafe {
            gl.delete_framebuffer(self.framebuffer);
            for buffer in self.buffers {
                gl.delete_renderbuffer(buffer);
            }
        }
    }

    fn resolve(&self, gl: &glow::Context, target: &Target) {
        unsafe {
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(self.framebuffer));
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(target.framebuffer));
            for attachment in [glow::COLOR_ATTACHMENT0, glow::COLOR_ATTACHMENT1] {
                gl.read_buffer(attachment);
                gl.draw_buffers(&[attachment]);
                gl.blit_framebuffer(
                    0,
                    0,
                    target.w,
                    target.h,
                    0,
                    0,
                    target.w,
                    target.h,
                    glow::COLOR_BUFFER_BIT,
                    glow::NEAREST,
                );
            }
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(target.framebuffer));
        }
    }
}
#[derive(Default)]
pub struct FrameStats {
    frames: u64,
    last: Option<std::time::Instant>,
    intervals: std::collections::VecDeque<u64>,
}

impl FrameStats {
    fn record(&mut self) {
        let now = std::time::Instant::now();
        if let Some(last) = self.last.replace(now) {
            if self.intervals.len() >= 240 {
                self.intervals.pop_front();
            }
            self.intervals.push_back((now - last).as_micros() as u64);
        }
        self.frames += 1;
    }

    pub fn snapshot(&self) -> Value {
        serde_json::json!({"frames":self.frames, "intervalsUs":self.intervals})
    }
}

pub struct Renderer {
    pub frame_stats: FrameStats,
    grid: glow::Program,
    grid_locations: HashMap<&'static str, glow::UniformLocation>,
    outline_locations: HashMap<&'static str, glow::UniformLocation>,
    effect_locations: Vec<Option<glow::UniformLocation>>,
    vao: glow::VertexArray,
    targets: HashMap<View, Target>,
    outline: glow::Program,
    pub extensions: BTreeMap<String, (String, [f32; 4])>,
    pub shader_error: Option<String>,
    pub antialiasing: Antialiasing,
    max_samples: i32,
    dirty: bool,
    start: std::time::Instant,
    program: glow::Program,
    bones: glow::Texture,
    shadow: Option<(glow::Framebuffer, glow::Texture)>,
    bone_rows: usize,
    matrices: Vec<Mat4>,
    morph_vertices: Vec<Vertex>,
    weights: Vec<f32>,
    white: glow::Texture,
    preview_sampler: glow::Sampler,
    models: HashMap<usize, Gpu>,
    uniforms: HashMap<&'static str, glow::UniformLocation>,
}
impl Renderer {
    pub fn supports_antialiasing(&self, level: Antialiasing) -> bool {
        level.samples() <= self.max_samples
    }

    fn compile(gl: &glow::Context, vertex: &str, fragment: &str) -> Result<glow::Program> {
        unsafe {
            let program = gl.create_program().map_err(anyhow::Error::msg)?;
            for (ty, src) in [
                (glow::VERTEX_SHADER, vertex),
                (glow::FRAGMENT_SHADER, fragment),
            ] {
                let s = gl.create_shader(ty).map_err(anyhow::Error::msg)?;
                gl.shader_source(s, src);
                gl.compile_shader(s);
                if !gl.get_shader_compile_status(s) {
                    let log = gl.get_shader_info_log(s);
                    gl.delete_shader(s);
                    gl.delete_program(program);
                    bail!("{log}");
                }
                gl.attach_shader(program, s);
                gl.delete_shader(s);
            }
            gl.link_program(program);
            if !gl.get_program_link_status(program) {
                let log = gl.get_program_info_log(program);
                gl.delete_program(program);
                bail!("{log}");
            }
            Ok(program)
        }
    }
    pub fn new(gl: &glow::Context, antialiasing: Antialiasing) -> Result<Self> {
        unsafe {
            let program =
                Self::compile(gl, include_str!("avatar.vert"), include_str!("avatar.frag"))?;
            let white = texture(gl, 1, 1, &[255; 4]);
            let preview_sampler = gl.create_sampler().map_err(anyhow::Error::msg)?;
            gl.sampler_parameter_i32(preview_sampler, glow::TEXTURE_MIN_FILTER, glow::LINEAR_MIPMAP_LINEAR as i32);
            gl.sampler_parameter_i32(preview_sampler, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
            let bones = gl.create_texture().map_err(anyhow::Error::msg)?;
            let uniforms = Self::uniforms(gl, program);
            let outline = Self::compile(gl, include_str!("grid.vert"), include_str!("outline.frag"))?;
            let grid = Self::compile(gl, include_str!("grid.vert"), include_str!("grid.frag"))?;
            let locations = |program, names: [&'static str; 6]| {
                names.into_iter().filter_map(|s| Some((s, gl.get_uniform_location(program, s)?))).collect()
            };
            Ok(Self {
                frame_stats: FrameStats::default(),
                outline,
                grid,
                grid_locations: locations(grid, ["inverseProjection", "showGrid", "studio", "subject", "footL", "footR"]),
                outline_locations: locations(outline, ["sceneColor", "objectIds", "radius", "selected", "tape", "clockTint"]),
                effect_locations: Vec::new(),
                vao: gl.create_vertex_array().map_err(anyhow::Error::msg)?,
                targets: HashMap::new(),
                program,
                bones,
                shadow: None,
                bone_rows: 0,
                matrices: Vec::new(),
                morph_vertices: Vec::new(),
                weights: Vec::new(),
                white,
                preview_sampler,
                models: HashMap::new(),
                uniforms,
                extensions: BTreeMap::new(),
                shader_error: None,
                antialiasing,
                max_samples: gl
                    .get_parameter_i32(glow::MAX_SAMPLES)
                    .min(gl.get_parameter_i32(glow::MAX_INTEGER_SAMPLES)),
                dirty: false,
                start: std::time::Instant::now(),
            })
        }
    }
    fn uniforms(
        gl: &glow::Context,
        program: glow::Program,
    ) -> HashMap<&'static str, glow::UniformLocation> {
        unsafe {
            [
                "pickId",
                "engineTime",
                "projection",
                "model",
                "bones",
                "snap",
                "affine",
                "ambient",
                "diffuse",
                "sceneLightCount",
                "lightPositions[0]",
                "lightConeRows[0]",
                "lightColors[0]",
                "albedo",
                "factor",
                "tint",
                "bits",
                "dither",
                "cutoff",
                "texels",
                "useColor",
                "view",
                "character",
                "materialMode",
                "shadeColor",
                "shadowMap", "shadowMatrix", "shadowLight", "depthPass",
                "armOcclusion",
            ]
            .into_iter()
            .filter_map(|s| Some((s, gl.get_uniform_location(program, s)?)))
            .collect()
        }
    }
    pub fn set_effect(&mut self, name: &str, body: Option<&str>, params: [f32; 4]) {
        match body {
            Some(s) => {
                if self.extensions.get(name).is_none_or(|(old, _)| old != s) {
                    self.dirty = true;
                }
                self.extensions
                    .insert(name.to_owned(), (s.to_owned(), params));
            }
            None => {
                if self.extensions.remove(name).is_some() {
                    self.dirty = true;
                }
            }
        }
    }
    fn refresh(&mut self, gl: &glow::Context) {
        if !self.dirty {
            return;
        }
        self.dirty = false;
        let mut functions = String::new();
        let mut chain = String::new();
        for (i, (_, (code, _))) in self.extensions.iter().enumerate() {
            functions += &format!(
                "uniform vec4 args{i};\nvec4 fx{i}(vec4 color,vec2 uv,float time,vec4 params){{\n{code}\n}}\n"
            );
            chain += &format!("result=fx{i}(result,uv,engineTime,args{i});\n");
        }
        let src = include_str!("avatar.frag")
            .replace("/* EFFECT_FUNCTIONS */", &functions)
            .replace("/* EFFECT_CHAIN */", &chain);
        match Self::compile(gl, include_str!("avatar.vert"), &src) {
            Ok(program) => {
                unsafe { gl.delete_program(self.program) };
                self.program = program;
                self.uniforms = Self::uniforms(gl, program);
                self.effect_locations = (0..self.extensions.len())
                    .map(|i| unsafe { gl.get_uniform_location(program, &format!("args{i}")) })
                    .collect();
                self.shader_error = None;
            }
            Err(e) => self.shader_error = Some(e.to_string()),
        }
    }
    pub fn paint(
        &mut self,
        gl: &glow::Context,
        projection: Mat4,
        draws: &[Draw],
        effect: Option<&Value>,
        options: &ViewOptions,
    ) {
        unsafe {
            let overlay = options.view == View::Overlay;
            if overlay && options.present {
                self.frame_stats.record();
            }
            self.refresh(gl);
            let mut viewport = [0; 4];
            gl.get_parameter_i32_slice(glow::VIEWPORT, &mut viewport);
            let [vx, vy, vw, vh] = viewport;
            let scale = effect
                .map_or(1., |v| v["renderScale"].as_f64().unwrap_or(0.4))
                .clamp(0.1, 1.);
            let w = ((vw as f64 * scale).round() as i32).max(1);
            let h = ((vh as f64 * scale).round() as i32).max(1);
            let samples = if effect.is_none() {
                self.antialiasing.samples().min(self.max_samples)
            } else {
                0
            };
            let original = gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING);
            let target = self.targets.entry(options.view).or_insert_with(|| {
                let pick_buffer = gl.create_buffer().unwrap();
                gl.bind_buffer(glow::PIXEL_PACK_BUFFER, Some(pick_buffer));
                gl.buffer_data_size(glow::PIXEL_PACK_BUFFER, 4, glow::STREAM_READ);
                gl.bind_buffer(glow::PIXEL_PACK_BUFFER, None);
                Target {
                    framebuffer: gl.create_framebuffer().unwrap(),
                    pick_buffer,
                    pick_fence: None,
                    ids: gl.create_texture().unwrap(),
                    color: gl.create_texture().unwrap(),
                    depth: gl.create_renderbuffer().unwrap(),
                    msaa: None,
                    msaa_request: (0, 0, 0),
                    w: 0,
                    h: 0,
                }
            });
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(target.framebuffer));
            if target.w != w || target.h != h {
                target.w = w;
                target.h = h;
                gl.bind_texture(glow::TEXTURE_2D, Some(target.color));
                gl.tex_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    glow::RGBA8 as i32,
                    w,
                    h,
                    0,
                    glow::RGBA,
                    glow::UNSIGNED_BYTE,
                    glow::PixelUnpackData::Slice(None),
                );
                gl.tex_parameter_i32(
                    glow::TEXTURE_2D,
                    glow::TEXTURE_MIN_FILTER,
                    glow::NEAREST as i32,
                );
                gl.bind_texture(glow::TEXTURE_2D, Some(target.ids));
                gl.tex_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    glow::R32UI as i32,
                    w,
                    h,
                    0,
                    glow::RED_INTEGER,
                    glow::UNSIGNED_INT,
                    glow::PixelUnpackData::Slice(None),
                );
                gl.tex_parameter_i32(
                    glow::TEXTURE_2D,
                    glow::TEXTURE_MIN_FILTER,
                    glow::NEAREST as i32,
                );
                gl.tex_parameter_i32(
                    glow::TEXTURE_2D,
                    glow::TEXTURE_MAG_FILTER,
                    glow::NEAREST as i32,
                );
                gl.bind_renderbuffer(glow::RENDERBUFFER, Some(target.depth));
                gl.renderbuffer_storage(glow::RENDERBUFFER, glow::DEPTH_COMPONENT24, w, h);
            }
            gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                Some(target.color),
                0,
            );
            gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::COLOR_ATTACHMENT1,
                glow::TEXTURE_2D,
                Some(target.ids),
                0,
            );
            gl.framebuffer_renderbuffer(
                glow::FRAMEBUFFER,
                glow::DEPTH_ATTACHMENT,
                glow::RENDERBUFFER,
                Some(target.depth),
            );
            if target.msaa_request != (w, h, samples) {
                target.msaa_request = (w, h, samples);
                if let Some(msaa) = target.msaa.take() {
                    msaa.delete(gl);
                }
                target.msaa = [8, 4, 2]
                    .into_iter()
                    .filter(|&level| level <= samples)
                    .find_map(|level| Multisample::allocate(gl, w, h, level));
            }
            gl.bind_framebuffer(
                glow::FRAMEBUFFER,
                Some(
                    target
                        .msaa
                        .as_ref()
                        .map_or(target.framebuffer, |msaa| msaa.framebuffer),
                ),
            );
            gl.draw_buffers(&[glow::COLOR_ATTACHMENT0, glow::COLOR_ATTACHMENT1]);
            let enable_multisample = target.msaa.is_some() && !gl.is_enabled(glow::MULTISAMPLE);
            if enable_multisample {
                gl.enable(glow::MULTISAMPLE);
            }
            let mut scissor = [0; 4];
            gl.get_parameter_i32_slice(glow::SCISSOR_BOX, &mut scissor);
            gl.scissor(0, 0, w, h);
            gl.viewport(0, 0, w, h);
            let bg = if overlay { 0. } else { 0.105 };
            gl.clear_color(bg, bg, bg, if overlay { 0. } else { 1. });
            gl.clear_buffer_f32_slice(glow::COLOR, 0, &[bg, bg, bg, if overlay { 0. } else { 1. }]);
            gl.clear_buffer_u32_slice(glow::COLOR, 1, &[0; 4]);
            gl.bind_vertex_array(Some(self.vao));
            if !overlay {
                gl.disable(glow::DEPTH_TEST);
                gl.disable(glow::BLEND);
                gl.disable(glow::CULL_FACE);
                gl.use_program(Some(self.grid));
                gl.uniform_matrix_4_f32_slice(
                    self.grid_locations.get("inverseProjection"),
                    false,
                    &projection.inverse().to_cols_array(),
                );
                gl.uniform_1_i32(
                    self.grid_locations.get("showGrid"),
                    i32::from(options.grid),
                );
                let preview = options.view == View::Preview;
                gl.uniform_1_i32(self.grid_locations.get("studio"), i32::from(preview));
                if preview && let Some(draw) = draws.first() {
                    let rig = &draw.avatar.rig;
                    let height = rig.human.get("head").map_or(1.6, |&i| rig.rest[i].w_axis.y.abs());
                    let hips = rig.human.get("hips").map_or(glam::Vec3::ZERO, |&i| {
                        draw.model.transform_point3(draw.pose[i].w_axis.truncate())
                    });
                    gl.uniform_3_f32(self.grid_locations.get("subject"),
                        hips.x, hips.z, height.max(0.1));
                    for (bone, uniform) in [("leftFoot","footL"), ("rightFoot","footR")] {
                        let (point, weight) = rig.human.get(bone).map_or((hips, 0.), |&i| {
                            let p = draw.model.transform_point3(draw.pose[i].w_axis.truncate());
                            (p, (1. - (p.y - rig.rest[i].w_axis.y).abs() / (height * 0.16).max(0.01)).clamp(0.,1.))
                        });
                        gl.uniform_3_f32(self.grid_locations.get(uniform), point.x, point.z, weight);
                    }
                }
                gl.draw_arrays(glow::TRIANGLES, 0, 3);
            }
            gl.enable(glow::DEPTH_TEST);
            gl.depth_mask(true);
            gl.clear_depth_f32(1.);
            gl.clear(glow::DEPTH_BUFFER_BIT);
            gl.disable(glow::CULL_FACE);
            gl.enable(glow::BLEND);
            gl.blend_func(glow::ONE, glow::ONE_MINUS_SRC_ALPHA);
            gl.use_program(Some(self.program));
            let u = |s: &str| self.uniforms.get(s);
            let f = |k: &str, d: f32| effect.and_then(|v| v[k].as_f64()).map_or(d, |v| v as f32);
            gl.uniform_1_f32(u("engineTime"), self.start.elapsed().as_secs_f32());
            for (location, (_, params)) in self.effect_locations.iter().zip(self.extensions.values()) {
                gl.uniform_4_f32_slice(location.as_ref(), params);
            }
            gl.uniform_1_i32(u("bones"), 1);
            gl.uniform_1_i32(
                u("sceneLightCount"),
                options
                    .lights
                    .as_ref()
                    .map_or(-1, |lights| lights.len() as i32),
            );
            if let Some(lights) = options.lights.as_ref().filter(|lights| !lights.is_empty()) {
                let positions: Vec<_> = lights.iter().map(|light| light.position_range).collect();
                let cones: Vec<_> = lights.iter().map(|light| light.cone_rows).collect();
                let colors: Vec<_> = lights.iter().map(|light| light.color_intensity).collect();
                gl.uniform_4_f32_slice(u("lightPositions[0]"), bytemuck::cast_slice(&positions));
                gl.uniform_4_f32_slice(u("lightConeRows[0]"), bytemuck::cast_slice(&cones));
                gl.uniform_4_f32_slice(u("lightColors[0]"), bytemuck::cast_slice(&colors));
            }
            gl.uniform_1_i32(u("albedo"), 0);
            gl.uniform_matrix_4_f32_slice(u("projection"), false, &projection.to_cols_array());
            for (name, v) in [
                (
                    "snap",
                    if effect.is_some() {
                        f("snapGrid", 120.)
                    } else {
                        0.
                    },
                ),
                (
                    "affine",
                    f("affine", if effect.is_some() { 1. } else { 0. }),
                ),
                (
                    "ambient",
                    if options.view == View::Preview {
                        0.79
                    } else if options.lights.is_some() {
                        // Keep a soft fill even outside the range of scene lights.
                        f("ambient", 0.5) + 0.2
                    } else {
                        f("ambient", 0.7)
                    },
                ),
                ("diffuse", f("diffuse", if options.view == View::Preview { 0.30 } else { 0.45 })),
                (
                    "bits",
                    if effect.is_some() {
                        f("colorBits", 5.)
                    } else {
                        0.
                    },
                ),
                ("dither", f("dither", 1.)),
                ("texels", f("textureSize", 0.)),
                (
                    "useColor",
                    if effect.is_none_or(|v| v["useVertexColors"] == true) {
                        1.
                    } else {
                        0.
                    },
                ),
            ] {
                gl.uniform_1_f32(u(name), v);
            }
            gl.uniform_1_i32(
                u("view"),
                ["final", "albedo", "uv", "light", "vcolor", "flat"]
                    .iter()
                    .position(|v| Some(*v) == effect.and_then(|e| e["view"].as_str()))
                    .unwrap_or(0) as i32,
            );
            self.models.retain(|_, g| {
                if Arc::strong_count(&g._source) > 1 {
                    return true;
                }
                for b in &g.buffers {
                    gl.delete_buffer(b.vbo);
                    gl.delete_buffer(b.ibo);
                }
                for t in &g.textures {
                    gl.delete_texture(*t);
                }
                false
            });
            // Share a single depth map across views, updating it for each pose.
            const SIZE: i32 = 1536;
            let key = options.lights.iter().flatten().enumerate()
                .find(|(_, l)| l.cone_rows[0][3] > 0. && l.color_intensity[3] > 0.
                    && l.position_range[3] > 0.05);
            gl.uniform_1_i32(u("shadowMap"), 2);
            gl.uniform_1_i32(u("shadowLight"), key.map_or(-1, |(i, _)| i as i32));
            if let Some((_, l)) = key {
                let [x, y, z, far] = l.position_range;
                let rows = l.cone_rows.map(|r| glam::Vec4::new(r[0], r[1], r[2], 0.));
                let basis = Mat4::from_cols(rows[0], rows[1], rows[2], glam::Vec4::W).transpose();
                let fov = 2. * l.cone_rows[0][3].acos();
                let matrix = Mat4::perspective_rh_gl(fov, 1., 0.03, far)
                    * basis * Mat4::from_translation(-glam::vec3(x, y, z));
                gl.uniform_matrix_4_f32_slice(u("shadowMatrix"), false, &matrix.to_cols_array());
            }
            for depth_pass in [true, false] {
                if depth_pass && key.is_none() {
                    continue;
                }
                gl.uniform_1_i32(u("depthPass"), depth_pass as i32);
                if key.is_some() {
                    gl.active_texture(glow::TEXTURE2);
                    let (fb, tex) = *self.shadow.get_or_insert_with(|| {
                        let fb = gl.create_framebuffer().unwrap();
                        let tex = gl.create_texture().unwrap();
                        gl.bind_texture(glow::TEXTURE_2D, Some(tex));
                        gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::DEPTH_COMPONENT24 as i32,
                            SIZE, SIZE, 0, glow::DEPTH_COMPONENT, glow::UNSIGNED_INT,
                            glow::PixelUnpackData::Slice(None));
                        for param in [glow::TEXTURE_MIN_FILTER, glow::TEXTURE_MAG_FILTER] {
                            gl.tex_parameter_i32(glow::TEXTURE_2D, param, glow::NEAREST as i32);
                        }
                        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fb));
                        gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::DEPTH_ATTACHMENT,
                            glow::TEXTURE_2D, Some(tex), 0);
                        gl.draw_buffer(glow::NONE);
                        gl.read_buffer(glow::NONE);
                        (fb, tex)
                    });
                    if depth_pass {
                        gl.bind_texture(glow::TEXTURE_2D, None);
                        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fb));
                        gl.viewport(0, 0, SIZE, SIZE);
                        gl.scissor(0, 0, SIZE, SIZE);
                        gl.clear(glow::DEPTH_BUFFER_BIT);
                    } else {
                        let main = target.msaa.as_ref().map_or(target.framebuffer, |m| m.framebuffer);
                        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(main));
                        gl.viewport(0, 0, w, h);
                        gl.scissor(0, 0, w, h);
                        gl.bind_texture(glow::TEXTURE_2D, Some(tex));
                    }
                    gl.active_texture(glow::TEXTURE0);
                }
                for (idx, draw) in draws.iter().enumerate() {
                    gl.uniform_1_u32(u("pickId"), 1 + idx as u32);
                    let mask = if overlay {
                        draw.arm_occlusion
                            .map_or([0.; 4], |[left, bottom, right, top]| {
                                [
                                    left * w as f32,
                                    bottom * h as f32,
                                    right * w as f32,
                                    top * h as f32,
                                ]
                            })
                    } else {
                        [0.; 4]
                    };
                    gl.uniform_4_f32_slice(u("armOcclusion"), &mask);
                    let a = &draw.avatar;
                    gl.uniform_1_i32(u("character"), i32::from(a.rig.human.contains_key("head")));
                    gl.active_texture(glow::TEXTURE0);
                    let gpu = self
                        .models
                        .entry(Arc::as_ptr(a) as usize)
                        .or_insert_with(|| {
                            let buffers = a
                                .parts
                                .iter()
                                .map(|p| {
                                    let vbo = gl.create_buffer().unwrap();
                                    let ibo = gl.create_buffer().unwrap();
                                    gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));
                                    gl.buffer_data_u8_slice(
                                        glow::ARRAY_BUFFER,
                                        bytemuck::cast_slice(&p.vertices),
                                        glow::STATIC_DRAW,
                                    );
                                    gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(ibo));
                                    gl.buffer_data_u8_slice(
                                        glow::ELEMENT_ARRAY_BUFFER,
                                        bytemuck::cast_slice(&p.indices),
                                        glow::STATIC_DRAW,
                                    );
                                    Buffer {
                                        vbo,
                                        ibo,
                                        morph: vec![],
                                    }
                                })
                                .collect();
                            Gpu {
                                skin_aliases: skin_aliases(&a.skins),
                                preview_mips: false,
                                buffers,
                                textures: a
                                    .images
                                    .iter()
                                    .map(|img| texture(gl, img.width(), img.height(), img.as_raw()))
                                    .collect(),
                                _source: a.clone(),
                            }
                        });
                    if options.view == View::Preview {
                        // Only the studio downsamples textures. Keep pixel filtering
                        // for the scene and overlay, including the PS1 effect.
                        if !gpu.preview_mips {
                            for &tex in &gpu.textures {
                                gl.bind_texture(glow::TEXTURE_2D, Some(tex));
                                gl.generate_mipmap(glow::TEXTURE_2D);
                            }
                            gpu.preview_mips = true;
                        }
                        gl.bind_sampler(0, Some(self.preview_sampler));
                    }
                    gl.uniform_4_f32_slice(u("tint"), &draw.tint);
                    // The texture is shared, but its contents are valid only for this pose.
                    let mut uploaded = None;
                    for (p, b) in a.parts.iter().zip(&mut gpu.buffers) {
                        let model = if let Some(skin) = p.skin {
                            let skin = gpu.skin_aliases[skin];
                            if uploaded != Some(skin) {
                                self.matrices.clear();
                                self.matrices.extend(a.skins[skin].iter().map(|(i, bind)| draw.pose[*i] * *bind));
                                gl.active_texture(glow::TEXTURE1);
                                gl.bind_texture(glow::TEXTURE_2D, Some(self.bones));
                                let rows = self.matrices.len();
                                let pixels = glow::PixelUnpackData::Slice(Some(bytemuck::cast_slice(&self.matrices)));
                                if self.bone_rows != rows || rows == 0 {
                                    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::NEAREST as i32);
                                    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::NEAREST as i32);
                                    gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA32F as i32,
                                        4, rows as i32, 0, glow::RGBA, glow::FLOAT, pixels);
                                    self.bone_rows = rows;
                                } else {
                                    gl.tex_sub_image_2d(glow::TEXTURE_2D, 0, 0, 0,
                                        4, rows as i32, glow::RGBA, glow::FLOAT, pixels);
                                }
                                uploaded = Some(skin);
                            }
                            draw.model
                        } else {
                            draw.model * draw.pose[p.node]
                        };
                        gl.uniform_matrix_4_f32_slice(u("model"), false, &model.to_cols_array());
                        gl.uniform_4_f32_slice(u("factor"), &p.factor);
                        let mode = if effect.is_some() {
                            0
                        } else if p.shade.is_some() {
                            2
                        } else {
                            i32::from(p.unlit)
                        };
                        gl.uniform_1_i32(u("materialMode"), mode);
                        gl.uniform_3_f32_slice(u("shadeColor"), &p.shade.unwrap_or([1.; 3]));
                        gl.uniform_1_f32(u("cutoff"), p.cutoff);
                        gl.active_texture(glow::TEXTURE0);
                        gl.bind_texture(
                            glow::TEXTURE_2D,
                            Some(p.texture.map_or(self.white, |i| gpu.textures[i])),
                        );
                        gl.bind_buffer(glow::ARRAY_BUFFER, Some(b.vbo));
                        let weights = &mut self.weights;
                        weights.clear();
                        weights.resize(p.morphs.len(), 0.);
                        for (name, v) in &draw.expressions {
                            if let Some(binds) = a.expressions.get(name) {
                                for &(node, index, weight) in binds {
                                    if node == p.node {
                                        if let Some(w) = weights.get_mut(index) {
                                            *w += v * weight;
                                        }
                                    }
                                }
                            }
                        }
                        if *weights != b.morph {
                            if !b.morph.is_empty() || weights.iter().any(|w| *w != 0.) {
                                let verts = &mut self.morph_vertices;
                                verts.clone_from(&p.vertices);
                                for (w, m) in weights.iter().zip(&p.morphs) {
                                    if *w != 0. {
                                        for (v, delta) in verts.iter_mut().zip(m) {
                                            for i in 0..3 {
                                                v.pos[i] += delta[i] * w;
                                            }
                                        }
                                    }
                                }
                                gl.buffer_sub_data_u8_slice(
                                    glow::ARRAY_BUFFER,
                                    0,
                                    bytemuck::cast_slice(verts),
                                );
                            }
                            std::mem::swap(&mut b.morph, weights);
                        }
                        gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(b.ibo));
                        for (i, (len, offset)) in
                            [(3, 0), (3, 12), (2, 24), (4, 32), (4, 48), (4, 64), (1, 80)]
                                .into_iter()
                                .enumerate()
                        {
                            gl.enable_vertex_attrib_array(i as u32);
                            gl.vertex_attrib_pointer_f32(
                                i as u32,
                                len,
                                glow::FLOAT,
                                false,
                                size_of::<Vertex>() as i32,
                                offset,
                            );
                        }
                        gl.draw_elements(
                            glow::TRIANGLES,
                            p.indices.len() as i32,
                            glow::UNSIGNED_INT,
                            0,
                        );
                    }
                }
            }
            if options.view == View::Preview {
                gl.bind_sampler(0, None);
            }
            if let Some(msaa) = &target.msaa {
                msaa.resolve(gl, target);
            }
            if enable_multisample {
                gl.disable(glow::MULTISAMPLE);
            }
            if let Some(PendingPick(fence)) = target.pick_fence {
                let status = gl.client_wait_sync(fence, 0, 0);
                if matches!(status, glow::CONDITION_SATISFIED | glow::ALREADY_SIGNALED) {
                    let mut sample = [0u8; 4];
                    gl.bind_buffer(glow::PIXEL_PACK_BUFFER, Some(target.pick_buffer));
                    gl.get_buffer_sub_data(glow::PIXEL_PACK_BUFFER, 0, &mut sample);
                    gl.bind_buffer(glow::PIXEL_PACK_BUFFER, None);
                    if let Some(pick) = options.pick.as_ref().filter(|pick| !pick.immediate) {
                        pick.result
                            .store(u32::from_ne_bytes(sample) as usize, Ordering::Relaxed);
                    }
                }
                if status != glow::TIMEOUT_EXPIRED {
                    gl.delete_sync(fence);
                    target.pick_fence = None;
                }
            }
            if let Some(pick) = options
                .pick
                .as_ref()
                .filter(|pick| pick.immediate || target.pick_fence.is_none())
            {
                let (x, y) = pick.pixel;
                let px = ((x - vx) as f64 * scale).floor() as i32;
                let py = ((y - vy) as f64 * scale).floor() as i32;
                if px >= 0 && py >= 0 && px < w && py < h {
                    gl.read_buffer(glow::COLOR_ATTACHMENT1);
                    if pick.immediate {
                        let mut sample = [0u8; 4];
                        gl.bind_buffer(glow::PIXEL_PACK_BUFFER, None);
                        gl.read_pixels(
                            px,
                            py,
                            1,
                            1,
                            glow::RED_INTEGER,
                            glow::UNSIGNED_INT,
                            glow::PixelPackData::Slice(Some(&mut sample)),
                        );
                        pick.result
                            .store(u32::from_ne_bytes(sample) as usize, Ordering::Relaxed);
                    } else {
                        gl.bind_buffer(glow::PIXEL_PACK_BUFFER, Some(target.pick_buffer));
                        gl.read_pixels(
                            px,
                            py,
                            1,
                            1,
                            glow::RED_INTEGER,
                            glow::UNSIGNED_INT,
                            glow::PixelPackData::BufferOffset(0),
                        );
                        target.pick_fence = gl
                            .fence_sync(glow::SYNC_GPU_COMMANDS_COMPLETE, 0)
                            .ok()
                            .map(PendingPick);
                        gl.bind_buffer(glow::PIXEL_PACK_BUFFER, None);
                    }
                } else {
                    pick.result.store(0, Ordering::Relaxed);
                }
            }
            gl.read_buffer(glow::COLOR_ATTACHMENT0);
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, original);
            gl.viewport(vx, vy, vw, vh);
            gl.scissor(scissor[0], scissor[1], scissor[2], scissor[3]);
            if !options.present {
                // Warm the same textures and framebuffer used by the visible overlay.
                gl.bind_framebuffer(glow::FRAMEBUFFER, original);
                gl.disable(glow::DEPTH_TEST);
                gl.depth_mask(false);
                return;
            }
            if options.selected.is_some() || options.vhs.is_some() {
                gl.disable(glow::DEPTH_TEST);
                gl.disable(glow::BLEND);
                gl.use_program(Some(self.outline));
                gl.active_texture(glow::TEXTURE0);
                gl.bind_texture(glow::TEXTURE_2D, Some(target.color));
                gl.active_texture(glow::TEXTURE1);
                gl.bind_texture(glow::TEXTURE_2D, Some(target.ids));
                for (name, value) in [
                    ("sceneColor", 0),
                    ("objectIds", 1),
                    ("radius", ((scale * 1.4).round() as i32).max(1)),
                ] {
                    gl.uniform_1_i32(self.outline_locations.get(name), value);
                }
                gl.uniform_1_u32(
                    self.outline_locations.get("selected"),
                    options.selected.map_or(0, |i| i as u32 + 1),
                );
                let [strength, bleed, noise, tracking, tint] = options.vhs.unwrap_or_default();
                let location = |name: &str| self.outline_locations.get(name);
                gl.uniform_4_f32(location("tape"), strength, bleed, noise, tracking);
                gl.uniform_2_f32(location("clockTint"), self.start.elapsed().as_secs_f32() % 4096., tint);
                gl.draw_arrays(glow::TRIANGLES, 0, 3);
                gl.active_texture(glow::TEXTURE0);
            } else {
                gl.blit_framebuffer(
                    0,
                    0,
                    w,
                    h,
                    vx,
                    vy,
                    vx + vw,
                    vy + vh,
                    glow::COLOR_BUFFER_BIT,
                    glow::NEAREST,
                );
            }
            gl.bind_framebuffer(glow::FRAMEBUFFER, original);
            gl.disable(glow::DEPTH_TEST);
            gl.depth_mask(false);
        }
    }
}
fn texture(gl: &glow::Context, w: u32, h: u32, rgba: &[u8]) -> glow::Texture {
    unsafe {
        let t = gl.create_texture().unwrap();
        gl.bind_texture(glow::TEXTURE_2D, Some(t));
        gl.tex_parameter_i32(
            glow::TEXTURE_2D,
            glow::TEXTURE_MIN_FILTER,
            glow::NEAREST as i32,
        );
        gl.tex_parameter_i32(
            glow::TEXTURE_2D,
            glow::TEXTURE_MAG_FILTER,
            glow::NEAREST as i32,
        );
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            glow::RGBA as i32,
            w as i32,
            h as i32,
            0,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            glow::PixelUnpackData::Slice(Some(rgba)),
        );
        t
    }
}
pub fn draw(
    ui: &egui::Ui,
    rect: egui::Rect,
    renderer: Arc<Mutex<Renderer>>,
    projection: Mat4,
    draws: Vec<Draw>,
    effect: Option<Value>,
    options: ViewOptions,
) {
    ui.painter().add(egui::PaintCallback {
        rect,
        callback: Arc::new(egui_glow::CallbackFn::new(move |_, painter| {
            renderer.lock().unwrap().paint(
                painter.gl(),
                projection,
                &draws,
                effect.as_ref(),
                &options,
            );
        })),
    });
}
