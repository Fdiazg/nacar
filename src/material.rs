//! Dibuja el nácar en la GPU, dentro del hueco (`El::effect`) que le deja la interfaz.

use rune::compose::{Compositor, DeviceKey, Frame};
use rune::wgpu;
use rune::render::CLIP_WGSL;

/// Marca del hueco en la vista. `effect_data` lleva [color al que ir, n.º de apertura, 0, 0].
pub const SLOT: u32 = 1;

struct Gpu {
    key: DeviceKey,
    format: wgpu::TextureFormat,
    pipeline: wgpu::RenderPipeline,
    uniform: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
}

#[derive(Default)]
pub struct NacreMaterial {
    gpu: Option<Gpu>,
    color: f32,
    pointer: [f32; 2],
    opening: f32,
    in_flight: bool,
}

impl Gpu {
    fn new(device: &wgpu::Device, key: DeviceKey, format: wgpu::TextureFormat) -> Gpu {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("nacar"),
            source: wgpu::ShaderSource::Wgsl(format!("{CLIP_WGSL}\n{}", include_str!("material.wgsl")).into()),
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("nacar"),
            size: 64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        // El backend de Rune pide el layout explícito: un uniform que leen los dos shaders.
        let group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("nacar"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("nacar"),
            bind_group_layouts: &[Some(&group_layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("nacar"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("nacar"),
            layout: &group_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() }],
        });
        Gpu { key, format, pipeline, uniform, bind_group }
    }
}

impl<S: 'static> Compositor<S> for NacreMaterial {
    fn render(&mut self, f: &mut Frame<'_, S>) {
        let (device, queue, key) = (f.device, f.queue, f.device_key());
        let clear = f.rt.clear_color();
        let (t, dt) = (f.rt.t, f.dt.min(0.1) as f32);
        let pointer = f.rt.pointer();
        f.ui.set_fade_stops(f.rt.fade_stops());
        f.ui.prepare(device, queue, &mut f.rt.text.atlas, &f.rt.instances, f.size);
        let NacreMaterial { gpu, color, pointer: light, opening, in_flight } = self;
        *in_flight = false;
        f.ui.draw_with(f.encoder, f.target, clear, &mut |pass, site| {
            if site.mark != SLOT {
                return;
            }
            if gpu.as_ref().is_none_or(|g| g.key != key || g.format != site.format) {
                *gpu = Some(Gpu::new(device, key, site.format));
            }
            let Some(g) = gpu.as_ref() else { return };
            let [x, y, w, h] = site.instance.rect;
            let goal = site.data[0];
            if *opening != site.data[1] {
                // Al abrir, el color ya está en su lugar: se abre decenas de veces al día.
                *opening = site.data[1];
                *color = goal;
            }
            // El color alcanza su destino en unos 300 ms, sin depender de los Hz.
            let approach = |value: &mut f32, target: f32, k: f32| *value += (target - *value) * (1.0 - (-k * dt).exp());
            approach(color, goal, 10.0);
            let p = pointer.map_or([0.0, 0.0], |(px, py)| {
                let s = site.scale.max(0.01);
                [((px * s - x) / w - 0.5).clamp(-0.5, 0.5), (0.5 - (py * s - y) / h).clamp(-0.5, 0.5)]
            });
            approach(&mut light[0], p[0], 3.0);
            approach(&mut light[1], p[1], 3.0);
            *in_flight = (goal - *color).abs() > 0.002 || (p[0] - light[0]).abs() + (p[1] - light[1]).abs() > 0.01;

            let u: [f32; 16] = [
                x, y, w, h,
                site.origin[0], site.origin[1], site.size[0] as f32, site.size[1] as f32,
                light[0], light[1], (t % 3600.0) as f32 + 7.0, *color,
                site.instance.radii[0].abs(), f32::from(u8::from(site.srgb_blend)), 0.0, 0.0,
            ];
            let bytes: Vec<u8> = u.iter().flat_map(|v| v.to_ne_bytes()).collect();
            queue.write_buffer(&g.uniform, 0, &bytes);
            pass.set_pipeline(&g.pipeline);
            pass.set_bind_group(0, &g.bind_group, &[]);
            pass.draw(0..4, 0..1);
        });
    }

    fn release_gpu(&mut self) {
        self.gpu = None;
    }

    /// A toda velocidad solo mientras el color viaja; el resto del tiempo la vista pide 30 por segundo.
    fn animating(&self) -> bool {
        self.in_flight
    }
}
