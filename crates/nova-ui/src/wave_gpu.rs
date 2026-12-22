//! Clips drawn by a shader (`docs/decisions/0002-canevas-gpu.md`): one instanced quad per
//! visible clip; body, title bar and two-tone waveform are computed per pixel from the peak
//! pyramids, uploaded once per change of the file set.

use std::collections::HashMap;
use std::sync::Arc;

use egui_wgpu::wgpu;
use egui_wgpu::wgpu::util::DeviceExt;
use egui_wgpu::{CallbackResources, CallbackTrait, ScreenDescriptor};
use nova_core::arrangement::AssetId;
use nova_engine::audio_data::{PEAK_LEVELS, Peaks};

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Instance {
    pub rect: [f32; 4],
    pub start_sample: f32,
    pub samples_per_px: f32,
    pub source: u32,
    pub peak_color: u32,
    pub rms_color: u32,
    pub source_len: f32,
    pub title_color: u32,
    pub body_color: u32,
    pub title_h: f32,
    pub radius: f32,
    pub amp: f32,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Globals {
    canvas_px: [f32; 2],
    pad: [f32; 2],
}

/// Peak pyramids of every file, flattened for the storage buffers.
#[derive(Debug, Default)]
pub struct Upload {
    pub version: u64,
    peaks: Vec<[f32; 4]>,
    levels: Vec<[u32; 2]>,
    /// Source index of each file in the buffers.
    pub index: HashMap<AssetId, u32>,
}

impl Upload {
    pub fn build(version: u64, files: &HashMap<AssetId, Arc<Peaks>>) -> Upload {
        let mut u = Upload { version, ..Default::default() };
        let mut ids: Vec<&AssetId> = files.keys().collect();
        ids.sort();
        for (n, id) in ids.into_iter().enumerate() {
            let p = &files[id];
            for l in 0..PEAK_LEVELS {
                let lv = p.levels.get(l).map(Vec::as_slice).unwrap_or_default();
                u.levels.push([u.peaks.len() as u32, lv.len() as u32]);
                u.peaks.extend_from_slice(lv);
            }
            u.index.insert(*id, n as u32);
        }
        // Storage buffers may not be empty.
        if u.peaks.is_empty() {
            u.peaks.push([0.0; 4]);
            u.levels.push([0, 0]);
        }
        u
    }
}

struct Resources {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    bind_group: Option<wgpu::BindGroup>,
    globals: wgpu::Buffer,
    instances: wgpu::Buffer,
    capacity: usize,
    count: u32,
    version: Option<u64>,
}

/// Creates the pipeline in the renderer's resources. Returns `false` when the adapter lacks
/// what the shader needs; the view then draws on the CPU.
pub fn register(rs: &egui_wgpu::RenderState) -> bool {
    let device = &rs.device;
    if device.limits().max_storage_buffers_per_shader_stage < 2 {
        return false;
    }
    let globals = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("nova wave globals"),
        size: std::mem::size_of::<Globals>() as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let storage = |binding| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only: true },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    };
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("nova wave"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            storage(1),
            storage(2),
        ],
    });
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("nova waveform"),
        source: wgpu::ShaderSource::Wgsl(include_str!("waveform.wgsl").into()),
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("nova wave"),
        bind_group_layouts: &[Some(&layout)],
        immediate_size: 0,
    });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("nova wave"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs_main"),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<Instance>() as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &wgpu::vertex_attr_array![
                    0 => Float32x4, 1 => Float32, 2 => Float32, 3 => Uint32, 4 => Uint32, 5 => Uint32, 6 => Float32,
                    7 => Uint32, 8 => Uint32, 9 => Float32, 10 => Float32, 11 => Float32
                ],
            })],
            compilation_options: Default::default(),
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs_main"),
            targets: &[Some(wgpu::ColorTargetState {
                format: rs.target_format,
                blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        multiview_mask: None,
        cache: None,
    });
    let capacity = 1024;
    let instances = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("nova wave instances"),
        size: (capacity * std::mem::size_of::<Instance>()) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    rs.renderer.write().callback_resources.insert(Resources {
        pipeline,
        layout,
        bind_group: None,
        globals,
        instances,
        capacity,
        count: 0,
        version: None,
    });
    true
}

/// Key in the egui context telling the view the pipeline exists.
pub const ENABLED: &str = "nova-gpu-waveforms";

pub fn enable(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique(ENABLED), true));
}

pub fn enabled(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(egui::Id::unique(ENABLED))).unwrap_or(false)
}

#[derive(Debug)]
pub struct WaveCallback {
    pub instances: Vec<Instance>,
    pub canvas_px: [f32; 2],
    pub upload: Arc<Upload>,
}

impl CallbackTrait for WaveCallback {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        _screen: &ScreenDescriptor,
        _encoder: &mut wgpu::CommandEncoder,
        resources: &mut CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        let Some(res) = resources.get_mut::<Resources>() else {
            return Vec::new();
        };
        if res.version != Some(self.upload.version) {
            let peaks = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("nova peaks"),
                contents: bytemuck::cast_slice(&self.upload.peaks),
                usage: wgpu::BufferUsages::STORAGE,
            });
            let levels = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("nova peak levels"),
                contents: bytemuck::cast_slice(&self.upload.levels),
                usage: wgpu::BufferUsages::STORAGE,
            });
            res.bind_group = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("nova wave"),
                layout: &res.layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: res.globals.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: peaks.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 2, resource: levels.as_entire_binding() },
                ],
            }));
            res.version = Some(self.upload.version);
        }
        if self.instances.len() > res.capacity {
            res.capacity = self.instances.len().next_power_of_two();
            res.instances = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("nova wave instances"),
                size: (res.capacity * std::mem::size_of::<Instance>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        queue.write_buffer(&res.instances, 0, bytemuck::cast_slice(&self.instances));
        queue.write_buffer(&res.globals, 0, bytemuck::bytes_of(&Globals { canvas_px: self.canvas_px, pad: [0.0; 2] }));
        res.count = self.instances.len() as u32;
        Vec::new()
    }

    fn paint(
        &self,
        _info: egui::PaintCallbackInfo,
        pass: &mut wgpu::RenderPass<'static>,
        resources: &CallbackResources,
    ) {
        let Some(res) = resources.get::<Resources>() else { return };
        let Some(bg) = &res.bind_group else { return };
        if res.count == 0 {
            return;
        }
        pass.set_pipeline(&res.pipeline);
        pass.set_bind_group(0, bg, &[]);
        pass.set_vertex_buffer(0, res.instances.slice(..));
        pass.draw(0..6, 0..res.count);
    }
}

/// Premultiplied RGBA8, as the shader unpacks it.
pub fn pack(c: egui::Color32) -> u32 {
    u32::from_le_bytes(c.to_array())
}
