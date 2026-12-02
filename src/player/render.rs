//! NV12 -> RGB on the GPU: Y (R8) + UV (RG8) textures, converted in a fragment shader inside an
//! egui_wgpu paint callback.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use eframe::egui_wgpu::{self, wgpu, CallbackResources, CallbackTrait};

use super::mf::VideoFrame;

pub static INSTALLED: AtomicBool = AtomicBool::new(false);

struct TargetFormat(wgpu::TextureFormat);

/// Must be called once with eframe's `CreationContext::wgpu_render_state` so the paint callback
/// knows the framebuffer format (eframe defaults: no MSAA, no depth buffer).
pub fn install(rs: &egui_wgpu::RenderState) {
    rs.renderer.write().callback_resources.insert(TargetFormat(rs.target_format));
    INSTALLED.store(true, Ordering::SeqCst);
}

const SHADER: &str = r#"
struct VOut { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32> };
struct Params { mode: vec4<f32> };
@group(0) @binding(0) var ty: texture_2d<f32>;
@group(0) @binding(1) var tuv: texture_2d<f32>;
@group(0) @binding(2) var smp: sampler;
@group(0) @binding(3) var<uniform> prm: Params;

@vertex fn vs(@builtin(vertex_index) i: u32) -> VOut {
    var p = array<vec2<f32>, 4>(vec2(-1.0, -1.0), vec2(1.0, -1.0), vec2(-1.0, 1.0), vec2(1.0, 1.0));
    var o: VOut;
    o.pos = vec4(p[i], 0.0, 1.0);
    o.uv = vec2((p[i].x + 1.0) * 0.5, (1.0 - p[i].y) * 0.5);
    return o;
}

@fragment fn fs(v: VOut) -> @location(0) vec4<f32> {
    let y = (textureSample(ty, smp, v.uv).r - 0.0627451) * 1.164384;
    let c = textureSample(tuv, smp, v.uv).rg - vec2(0.5, 0.5);
    var rgb: vec3<f32>;
    if (prm.mode.x > 0.5) { // BT.709
        rgb = vec3(y + 1.792741 * c.y, y - 0.213249 * c.x - 0.532909 * c.y, y + 2.112402 * c.x);
    } else { // BT.601
        rgb = vec3(y + 1.596027 * c.y, y - 0.391762 * c.x - 0.812968 * c.y, y + 2.017232 * c.x);
    }
    return vec4(clamp(rgb, vec3(0.0), vec3(1.0)), 1.0);
}
"#;

struct Tex {
    w: u32,
    h: u32,
    y: wgpu::Texture,
    uv: wgpu::Texture,
    params: wgpu::Buffer,
    bind: wgpu::BindGroup,
}

struct Gpu {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    players: HashMap<u64, Tex>,
}

impl Gpu {
    fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Gpu {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("player nv12"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let tex_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("player nv12"),
            entries: &[
                tex_entry(0),
                tex_entry(1),
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("player nv12"),
            bind_group_layouts: &[Some(&layout)],
            ..Default::default()
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("player nv12"),
            layout: Some(&pl),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("player nv12"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Gpu { pipeline, layout, sampler, players: HashMap::new() }
    }

    fn make_tex(&self, device: &wgpu::Device, w: u32, h: u32) -> Tex {
        let mk = |w, h, format| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some("player plane"),
                size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            })
        };
        let y = mk(w, h, wgpu::TextureFormat::R8Unorm);
        let uv = mk(w / 2, h / 2, wgpu::TextureFormat::Rg8Unorm);
        let params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("player params"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let yv = y.create_view(&Default::default());
        let uvv = uv.create_view(&Default::default());
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("player nv12"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&yv) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&uvv) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                wgpu::BindGroupEntry { binding: 3, resource: params.as_entire_binding() },
            ],
        });
        Tex { w, h, y, uv, params, bind }
    }
}

pub struct VideoCallback {
    pub id: u64,
    /// New frame to upload (taken by `prepare`).
    pub pending: Arc<Mutex<Option<Arc<VideoFrame>>>>,
}

impl CallbackTrait for VideoCallback {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        _screen: &egui_wgpu::ScreenDescriptor,
        _encoder: &mut wgpu::CommandEncoder,
        res: &mut CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        if res.get::<Gpu>().is_none() {
            let Some(fmt) = res.get::<TargetFormat>().map(|f| f.0) else { return Vec::new() };
            res.insert(Gpu::new(device, fmt));
        }
        let frame = self.pending.lock().unwrap().take();
        let Some(f) = frame else { return Vec::new() };
        let gpu = res.get_mut::<Gpu>().unwrap();
        let need_new = gpu.players.get(&self.id).map(|t| t.w != f.width || t.h != f.height).unwrap_or(true);
        if need_new {
            let t = gpu.make_tex(device, f.width, f.height);
            gpu.players.insert(self.id, t);
        }
        let t = &gpu.players[&self.id];
        let mode: [f32; 4] = [if f.height >= 720 { 1.0 } else { 0.0 }, 0.0, 0.0, 0.0];
        let mut mb = [0u8; 16];
        for (i, v) in mode.iter().enumerate() {
            mb[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
        }
        queue.write_buffer(&t.params, 0, &mb);
        let write = |tex: &wgpu::Texture, data: &[u8], w: u32, h: u32, bpp: u32| {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: tex,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                data,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * bpp), rows_per_image: Some(h) },
                wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            );
        };
        write(&t.y, &f.y, f.width, f.height, 1);
        write(&t.uv, &f.uv, f.width / 2, f.height / 2, 2);
        Vec::new()
    }

    fn paint(
        &self,
        _info: eframe::egui::PaintCallbackInfo,
        rp: &mut wgpu::RenderPass<'static>,
        res: &CallbackResources,
    ) {
        let Some(gpu) = res.get::<Gpu>() else { return };
        let Some(t) = gpu.players.get(&self.id) else { return };
        rp.set_pipeline(&gpu.pipeline);
        rp.set_bind_group(0, &t.bind, &[]);
        rp.draw(0..4, 0..1);
    }
}

/// Drop GPU textures of a player that went away (called lazily; harmless if never called).
#[allow(dead_code)]
pub fn forget(res: &mut CallbackResources, id: u64) {
    if let Some(g) = res.get_mut::<Gpu>() {
        g.players.remove(&id);
    }
}
