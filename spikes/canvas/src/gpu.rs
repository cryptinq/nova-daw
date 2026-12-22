//! Waveform renderer: peak pyramid uploaded once, one instanced quad per visible clip.

use eframe::egui_wgpu::{self, CallbackResources, CallbackTrait, ScreenDescriptor};
use eframe::wgpu;
use eframe::wgpu::util::DeviceExt;

use crate::{LEVELS, Source};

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
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Globals {
    canvas_px: [f32; 2],
    pad: [f32; 2],
}

pub struct WaveResources {
    pipeline: wgpu::RenderPipeline,
    bind_group: wgpu::BindGroup,
    globals: wgpu::Buffer,
    instances: wgpu::Buffer,
    capacity: usize,
    count: u32,
}

/// Uploads every source's pyramid and stores the pipeline in the egui renderer.
pub fn register(rs: &egui_wgpu::RenderState, sources: &[Source]) {
    let device = &rs.device;
    let mut peaks: Vec<[f32; 4]> = Vec::new();
    let mut levels: Vec<[u32; 2]> = Vec::new();
    for s in sources {
        for l in 0..LEVELS {
            levels.push([peaks.len() as u32, s.levels[l].len() as u32]);
            peaks.extend_from_slice(&s.levels[l]);
        }
    }
    let peaks_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("peaks"),
        contents: bytemuck::cast_slice(&peaks),
        usage: wgpu::BufferUsages::STORAGE,
    });
    let levels_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("levels"),
        contents: bytemuck::cast_slice(&levels),
        usage: wgpu::BufferUsages::STORAGE,
    });
    let globals = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("wave globals"),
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
        label: Some("wave"),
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
    let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("wave"),
        layout: &layout,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: globals.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 1, resource: peaks_buf.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 2, resource: levels_buf.as_entire_binding() },
        ],
    });
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("waveform"),
        source: wgpu::ShaderSource::Wgsl(include_str!("waveform.wgsl").into()),
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("wave"),
        bind_group_layouts: &[Some(&layout)],
        immediate_size: 0,
    });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("wave"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs_main"),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<Instance>() as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &wgpu::vertex_attr_array![
                    0 => Float32x4, 1 => Float32, 2 => Float32, 3 => Uint32, 4 => Uint32, 5 => Uint32, 6 => Float32,
                    7 => Uint32, 8 => Uint32, 9 => Float32, 10 => Float32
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
    let capacity = 4096;
    let instances = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("wave instances"),
        size: (capacity * std::mem::size_of::<Instance>()) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    rs.renderer.write().callback_resources.insert(WaveResources {
        pipeline,
        bind_group,
        globals,
        instances,
        capacity,
        count: 0,
    });
}

pub struct WaveCallback {
    pub instances: Vec<Instance>,
    pub canvas_px: [f32; 2],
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
        let Some(res) = resources.get_mut::<WaveResources>() else {
            return Vec::new();
        };
        if self.instances.len() > res.capacity {
            res.capacity = self.instances.len().next_power_of_two();
            res.instances = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("wave instances"),
                size: (res.capacity * std::mem::size_of::<Instance>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        queue.write_buffer(&res.instances, 0, bytemuck::cast_slice(&self.instances));
        queue.write_buffer(
            &res.globals,
            0,
            bytemuck::bytes_of(&Globals { canvas_px: self.canvas_px, pad: [0.0; 2] }),
        );
        res.count = self.instances.len() as u32;
        Vec::new()
    }

    fn paint(
        &self,
        _info: eframe::egui::PaintCallbackInfo,
        pass: &mut wgpu::RenderPass<'static>,
        resources: &CallbackResources,
    ) {
        let Some(res) = resources.get::<WaveResources>() else {
            return;
        };
        if res.count == 0 {
            return;
        }
        pass.set_pipeline(&res.pipeline);
        pass.set_bind_group(0, &res.bind_group, &[]);
        pass.set_vertex_buffer(0, res.instances.slice(..));
        pass.draw(0..6, 0..res.count);
    }
}
