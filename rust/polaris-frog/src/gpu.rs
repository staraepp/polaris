//! The renderer: uploads his meshes and the baked room once, then draws a list of objects into an
//! offscreen picture (4× multisampled, depth tested, premultiplied alpha) that a host composites.
//!
//! The host owns the device. `Renderer::render` draws into a target kept per `key`, so several
//! frogs (the dashboard's and a settings preview) can share one renderer; `Renderer::blit` draws a
//! target's picture into any render pass whose viewport is where it should go.

use crate::env::{self, Baked};
use crate::mesh::{Mesh, Vertex, srgb};
use crate::pose::{Draw, Kind, MeshId};
use bytemuck::{Pod, Zeroable};
use glam::{Mat3, Mat4, Vec3, Vec4};
use std::collections::HashMap;
use std::ops::Range;
use wgpu::util::DeviceExt;

const SAMPLES: u32 = 4;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const PICTURE: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const MAX_OBJECTS: usize = 128;
/// The camera, as in the component: 24° from (0, 0.6, 6.6) towards (0, 0.32, 0).
const EYE: Vec3 = Vec3::new(0.0, 0.6, 6.6);
const LOOK: Vec3 = Vec3::new(0.0, 0.32, 0.0);
const FOV_DEG: f32 = 24.0;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Globals {
    view_proj: [[f32; 4]; 4],
    eye: [f32; 4],
    key_dir: [f32; 4],
    key_col: [f32; 4],
    rim_dir: [f32; 4],
    rim_col: [f32; 4],
    sky: [f32; 4],
    ground: [f32; 4],
    misc: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Object {
    model: [[f32; 4]; 4],
    nmat: [[f32; 4]; 4],
    base: [f32; 4],
    a: [f32; 4],
    sheen: [f32; 4],
    k: [f32; 4],
}

struct Target {
    size: (u32, u32),
    color: wgpu::TextureView,
    depth: wgpu::TextureView,
    picture: wgpu::Texture,
    picture_view: wgpu::TextureView,
    blit_group: wgpu::BindGroup,
}

/// What to draw into a target.
pub struct Frame<'a> {
    /// The picture's size in pixels.
    pub size: (u32, u32),
    pub draws: &'a [Draw],
}

pub struct Renderer {
    opaque: wgpu::RenderPipeline,
    blend: wgpu::RenderPipeline,
    glass: wgpu::RenderPipeline,
    wing: wgpu::RenderPipeline,
    shade: wgpu::RenderPipeline,
    blit: wgpu::RenderPipeline,
    blit_layout: wgpu::BindGroupLayout,
    blit_sampler: wgpu::Sampler,
    group: wgpu::BindGroup,
    globals: wgpu::Buffer,
    objects: wgpu::Buffer,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    ranges: HashMap<MeshId, (Range<u32>, i32)>,
    targets: HashMap<u64, Target>,
}

fn lights() -> (Vec3, Vec3, Vec3, Vec3) {
    let key_dir = Vec3::new(-2.2, 3.2, 4.0).normalize();
    let rim_dir = Vec3::new(2.5, 1.5, -3.0).normalize();
    (key_dir, Vec3::splat(1.5), rim_dir, srgb("#f2ffd0") * 1.6)
}

impl Renderer {
    /// `format` is the format of the surface later passed to `blit`.
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Renderer {
        let shapes = crate::shapes();
        let meshes: Vec<(MeshId, Mesh)> = vec![
            (MeshId::Body, shapes.body.clone()),
            (MeshId::Eye, shapes.eye.clone()),
            (MeshId::Happy, shapes.happy.clone()),
            (MeshId::LensRim, shapes.lens_rim.clone()),
            (MeshId::Lens, shapes.lens.clone()),
            (MeshId::Temple, shapes.temple.clone()),
            (MeshId::TempleMirror, shapes.temple.mirrored_x()),
            (MeshId::Bridge, shapes.bridge()),
            (MeshId::Sphere, shapes.sphere.clone()),
            (MeshId::Drop, shapes.drop.clone()),
            (MeshId::Shadow, shapes.shadow.clone()),
        ];
        let (mut verts, mut idx) = (Vec::<Vertex>::new(), Vec::<u32>::new());
        let mut ranges = HashMap::new();
        for (id, m) in &meshes {
            let first = idx.len() as u32;
            ranges.insert(*id, (first..first + m.indices.len() as u32, verts.len() as i32));
            verts.extend_from_slice(&m.vertices);
            idx.extend_from_slice(&m.indices);
        }
        let vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("frog vertices"), contents: bytemuck::cast_slice(&verts), usage: wgpu::BufferUsages::VERTEX });
        let indices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("frog indices"), contents: bytemuck::cast_slice(&idx), usage: wgpu::BufferUsages::INDEX });

        // The baked room, as a half-float array: one layer per roughness, then diffuse.
        let baked = Baked::new();
        let env_texture = device.create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: Some("frog environment"),
                size: wgpu::Extent3d { width: env::WIDTH, height: env::HEIGHT, depth_or_array_layers: env::LAYERS as u32 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba16Float,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &baked.texture_bytes(),
        );
        let env_view = env_texture.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() });
        let env_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let globals = device.create_buffer(&wgpu::BufferDescriptor { label: Some("frog globals"), size: std::mem::size_of::<Globals>() as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let objects = device.create_buffer(&wgpu::BufferDescriptor { label: Some("frog objects"), size: (MAX_OBJECTS * std::mem::size_of::<Object>()) as u64, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });

        let entry = |binding: u32, ty: wgpu::BindingType, visibility: wgpu::ShaderStages| wgpu::BindGroupLayoutEntry { binding, visibility, ty, count: None };
        let both = wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT;
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("frog layout"),
            entries: &[
                entry(0, wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }, both),
                entry(1, wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: true }, has_dynamic_offset: false, min_binding_size: None }, both),
                entry(2, wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2Array, multisampled: false }, wgpu::ShaderStages::FRAGMENT),
                entry(3, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), wgpu::ShaderStages::FRAGMENT),
            ],
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("frog group"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: globals.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: objects.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&env_view) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(&env_sampler) },
            ],
        });

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("frog shader"), source: wgpu::ShaderSource::Wgsl(include_str!("frog.wgsl").into()) });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("frog pipeline layout"), bind_group_layouts: &[&layout], push_constant_ranges: &[] });
        let attributes = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x3];
        let make = |label: &str, blend: Option<wgpu::BlendState>, depth_write: bool, cull: Option<wgpu::Face>| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_main"),
                    compilation_options: Default::default(),
                    buffers: &[wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<Vertex>() as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes: &attributes }],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_main"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState { format: PICTURE, blend, write_mask: wgpu::ColorWrites::ALL })],
                }),
                primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleList, front_face: wgpu::FrontFace::Ccw, cull_mode: cull, ..Default::default() },
                depth_stencil: Some(wgpu::DepthStencilState { format: DEPTH, depth_write_enabled: depth_write, depth_compare: wgpu::CompareFunction::LessEqual, stencil: Default::default(), bias: Default::default() }),
                multisample: wgpu::MultisampleState { count: SAMPLES, mask: !0, alpha_to_coverage_enabled: false },
                multiview: None,
                cache: None,
            })
        };
        // three.js's NormalBlending: colour by alpha, alpha accumulates.
        let alpha = Some(wgpu::BlendState {
            color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::SrcAlpha, dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha, operation: wgpu::BlendOperation::Add },
            alpha: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha, operation: wgpu::BlendOperation::Add },
        });
        let opaque = make("frog opaque", None, true, Some(wgpu::Face::Back));
        let blend = make("frog blend", alpha, true, Some(wgpu::Face::Back));
        let glass = make("frog glass", alpha, false, None);
        let wing = make("frog wing", alpha, false, Some(wgpu::Face::Back));
        let shade = make("frog shade", alpha, false, None);

        // Compositing: the picture is premultiplied, so it goes over with (1, 1 - alpha).
        let blit_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("frog blit layout"),
            entries: &[
                entry(0, wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }, wgpu::ShaderStages::FRAGMENT),
                entry(1, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), wgpu::ShaderStages::FRAGMENT),
            ],
        });
        let blit_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("frog blit pipeline layout"), bind_group_layouts: &[&blit_layout], push_constant_ranges: &[] });
        let over = wgpu::BlendState {
            color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha, operation: wgpu::BlendOperation::Add },
            alpha: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha, operation: wgpu::BlendOperation::Add },
        };
        let blit = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("frog blit"),
            layout: Some(&blit_pipeline_layout),
            vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs_blit"), compilation_options: Default::default(), buffers: &[] },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some(if format.is_srgb() { "fs_blit_srgb" } else { "fs_blit" }),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format, blend: Some(over), write_mask: wgpu::ColorWrites::ALL })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });
        let blit_sampler = device.create_sampler(&wgpu::SamplerDescriptor { mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, ..Default::default() });

        Renderer { opaque, blend, glass, wing, shade, blit, blit_layout, blit_sampler, group, globals, objects, vertices, indices, ranges, targets: HashMap::new() }
    }

    fn target(&mut self, device: &wgpu::Device, key: u64, size: (u32, u32)) -> &Target {
        let fresh = self.targets.get(&key).is_none_or(|t| t.size != size);
        if fresh {
            let extent = wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 };
            let make = |label: &str, format, samples, usage| device.create_texture(&wgpu::TextureDescriptor { label: Some(label), size: extent, mip_level_count: 1, sample_count: samples, dimension: wgpu::TextureDimension::D2, format, usage, view_formats: &[] });
            let color = make("frog color", PICTURE, SAMPLES, wgpu::TextureUsages::RENDER_ATTACHMENT).create_view(&Default::default());
            let depth = make("frog depth", DEPTH, SAMPLES, wgpu::TextureUsages::RENDER_ATTACHMENT).create_view(&Default::default());
            let picture = make("frog picture", PICTURE, 1, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC);
            let picture_view = picture.create_view(&Default::default());
            let blit_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("frog blit group"),
                layout: &self.blit_layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&picture_view) },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.blit_sampler) },
                ],
            });
            self.targets.insert(key, Target { size, color, depth, picture, picture_view, blit_group });
        }
        &self.targets[&key]
    }

    /// Draws a frame into the target kept under `key` (made, or remade at a new size).
    pub fn render(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, key: u64, frame: Frame<'_>) {
        let size = (frame.size.0.max(1), frame.size.1.max(1));
        self.target(device, key, size);

        let aspect = size.0 as f32 / size.1 as f32;
        let view = Mat4::look_at_rh(EYE, LOOK, Vec3::Y);
        let proj = Mat4::perspective_rh(FOV_DEG.to_radians(), aspect, 0.1, 50.0);
        let (key_dir, key_col, rim_dir, rim_col) = lights();
        let globals = Globals {
            view_proj: (proj * view).to_cols_array_2d(),
            eye: EYE.extend(1.0).to_array(),
            key_dir: key_dir.extend(0.0).to_array(),
            key_col: key_col.extend(0.0).to_array(),
            rim_dir: rim_dir.extend(0.0).to_array(),
            rim_col: rim_col.extend(0.0).to_array(),
            sky: (Vec3::ONE * 0.35).extend(0.0).to_array(),
            ground: (srgb("#3a5a1a") * 0.35).extend(0.0).to_array(),
            // Environment intensity and exposure.
            misc: [0.85, 1.05, 0.0, 0.0],
        };
        queue.write_buffer(&self.globals, 0, bytemuck::bytes_of(&globals));

        // Opaque things first, then the blended ones from far to near, as three.js sorts them.
        let depth_of = |d: &Draw| (proj * view * d.model.w_axis).z / (proj * view * d.model.w_axis).w.max(1e-6);
        let mut order: Vec<&Draw> = frame.draws.iter().filter(|d| d.surface.kind == Kind::Opaque).collect();
        let mut blended: Vec<&Draw> = frame.draws.iter().filter(|d| d.surface.kind != Kind::Opaque).collect();
        blended.sort_by(|a, b| depth_of(b).total_cmp(&depth_of(a)));
        order.extend(blended);
        order.truncate(MAX_OBJECTS);

        let objects: Vec<Object> = order
            .iter()
            .map(|d| {
                let s = &d.surface;
                let normal_matrix = Mat4::from_mat3(Mat3::from_mat4(d.model).inverse().transpose());
                Object {
                    model: d.model.to_cols_array_2d(),
                    nmat: normal_matrix.to_cols_array_2d(),
                    base: s.color.extend(s.opacity).to_array(),
                    a: [s.roughness, s.coat, s.coat_roughness, s.sheen_roughness],
                    sheen: s.sheen.extend(if s.vertex_colors { 1.0 } else { 0.0 }).to_array(),
                    k: Vec4::new(if s.kind == Kind::Shade { 1.0 } else { 0.0 }, 0.0, 0.0, 0.0).to_array(),
                }
            })
            .collect();
        queue.write_buffer(&self.objects, 0, bytemuck::cast_slice(&objects));

        let target = &self.targets[&key];
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("frog frame") });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("frog pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target.color,
                    depth_slice: None,
                    resolve_target: Some(&target.picture_view),
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Discard },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &target.depth,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Discard }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_bind_group(0, &self.group, &[]);
            pass.set_vertex_buffer(0, self.vertices.slice(..));
            pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint32);
            for (i, d) in order.iter().enumerate() {
                let pipeline = match d.surface.kind {
                    Kind::Opaque => &self.opaque,
                    Kind::Blend => &self.blend,
                    Kind::Glass => &self.glass,
                    Kind::Wing => &self.wing,
                    Kind::Shade => &self.shade,
                };
                let (range, base) = &self.ranges[&d.mesh];
                pass.set_pipeline(pipeline);
                pass.draw_indexed(range.clone(), *base, i as u32..i as u32 + 1);
            }
        }
        queue.submit(Some(encoder.finish()));
    }

    /// Draws a target's picture over the pass's viewport. False if nothing was rendered for `key`.
    pub fn blit(&self, pass: &mut wgpu::RenderPass<'_>, key: u64) -> bool {
        let Some(target) = self.targets.get(&key) else { return false };
        pass.set_pipeline(&self.blit);
        pass.set_bind_group(0, &target.blit_group, &[]);
        pass.draw(0..3, 0..1);
        true
    }

    /// Drops a target nobody draws any more.
    pub fn forget(&mut self, key: u64) {
        self.targets.remove(&key);
    }

    /// The picture last rendered under `key`, as straight (not premultiplied) RGBA8 rows, top first.
    pub fn read(&self, device: &wgpu::Device, queue: &wgpu::Queue, key: u64) -> Option<(u32, u32, Vec<u8>)> {
        let target = self.targets.get(&key)?;
        let (w, h) = target.size;
        let row = (w * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = device.create_buffer(&wgpu::BufferDescriptor { label: Some("frog readback"), size: (row * h) as u64, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo { texture: &target.picture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyBufferInfo { buffer: &buffer, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(h) } },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        queue.submit(Some(encoder.finish()));
        let (tx, rx) = std::sync::mpsc::channel();
        buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        device.poll(wgpu::PollType::wait_indefinitely()).ok()?;
        rx.recv().ok()?.ok()?;
        let data = buffer.slice(..).get_mapped_range();
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h as usize {
            for px in data[y * row as usize..y * row as usize + w as usize * 4].chunks_exact(4) {
                let a = px[3] as f32 / 255.0;
                if a <= 0.0 {
                    out.extend_from_slice(&[0, 0, 0, 0]);
                } else {
                    out.extend(px[..3].iter().map(|c| ((*c as f32 / a).round().min(255.0)) as u8));
                    out.push(px[3]);
                }
            }
        }
        drop(data);
        buffer.unmap();
        Some((w, h, out))
    }
}
