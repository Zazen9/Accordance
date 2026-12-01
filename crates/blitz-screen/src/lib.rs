//! Uploads packed I420 planes and draws them into a Vello texture with wgpu.
#![cfg(not(target_arch = "wasm32"))]

use dioxus_native::{CustomPaintCtx, CustomPaintSource, DeviceHandle, TextureHandle};
use std::{
    sync::{Arc, Weak},
    time::{Duration, Instant},
};
use voice_engine::VideoFrame;

/// BT.601 limited range, the same conversion as the WebGL viewer
const SHADER: &str = r#"
@group(0) @binding(0) var ty: texture_2d<f32>;
@group(0) @binding(1) var tu: texture_2d<f32>;
@group(0) @binding(2) var tv: texture_2d<f32>;
@group(0) @binding(3) var smp: sampler;

struct Out { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32> };

@vertex fn vs(@builtin(vertex_index) i: u32) -> Out {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var out: Out;
    out.pos = vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
    out.uv = vec2<f32>(p.x, 1.0 - p.y);
    return out;
}

@fragment fn fs(in: Out) -> @location(0) vec4<f32> {
    let y = 1.1643 * (textureSample(ty, smp, in.uv).r - 0.0625);
    let u = textureSample(tu, smp, in.uv).r - 0.5;
    let v = textureSample(tv, smp, in.uv).r - 0.5;
    return vec4<f32>(y + 1.5958 * v, y - 0.39173 * u - 0.8129 * v, y + 2.017 * u, 1.0);
}
"#;

struct Planes {
    width: u32,
    height: u32,
    textures: [wgpu::Texture; 3],
    bind_group: wgpu::BindGroup,
}

struct Output {
    width: u32,
    height: u32,
    texture: wgpu::Texture,
    handle: TextureHandle,
}

struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    planes: Option<Planes>,
    output: Option<Output>,
}

/// counts what was displayed, printed once a second
struct Stats {
    since: Instant,
    shown: u32,
    skipped: u64,
    previous_sequence: Option<u64>,
    receive_to_submit: Duration,
    paints: u32,
    upload_submit_cpu: Duration,
}

/// Draws only the latest decoded frame and reuses the GPU textures between draws.
pub struct VideoSource<F> {
    latest_frame: F,
    gpu: Option<Gpu>,
    last_frame: Weak<VideoFrame>,
    stats: Option<Stats>,
}

impl<F> VideoSource<F> {
    pub fn new(latest_frame: F, diagnostics: bool) -> Self {
        Self {
            latest_frame,
            gpu: None,
            last_frame: Weak::new(),
            stats: diagnostics.then(Stats::new),
        }
    }
}

impl Stats {
    fn new() -> Self {
        Self {
            since: Instant::now(),
            shown: 0,
            skipped: 0,
            previous_sequence: None,
            receive_to_submit: Duration::ZERO,
            paints: 0,
            upload_submit_cpu: Duration::ZERO,
        }
    }
}

impl Gpu {
    fn new(handle: &DeviceHandle) -> Self {
        let device = handle.device.clone();
        let queue = handle.queue.clone();
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("i420"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let texture_entry = |binding| wgpu::BindGroupLayoutEntry {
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
            label: Some("i420 planes"),
            entries: &[
                texture_entry(0),
                texture_entry(1),
                texture_entry(2),
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("i420"),
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("i420 to rgba"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs"),
                targets: &[Some(wgpu::TextureFormat::Rgba8Unorm.into())],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        Self {
            device,
            queue,
            pipeline,
            layout,
            sampler,
            planes: None,
            output: None,
        }
    }

    fn plane_texture(&self, width: u32, height: u32) -> wgpu::Texture {
        self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("i420 plane"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        })
    }

    /// the plane textures for frames of this size, made again when the size changes
    fn planes_for(&mut self, width: u32, height: u32) -> &Planes {
        if self
            .planes
            .as_ref()
            .is_none_or(|planes| planes.width != width || planes.height != height)
        {
            let (cw, ch) = (width.div_ceil(2), height.div_ceil(2));
            let textures = [
                self.plane_texture(width, height),
                self.plane_texture(cw, ch),
                self.plane_texture(cw, ch),
            ];
            let views: Vec<_> = textures
                .iter()
                .map(|t| t.create_view(&Default::default()))
                .collect();
            let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("i420 planes"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&views[0]),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&views[1]),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(&views[2]),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                ],
            });

            self.planes = Some(Planes {
                width,
                height,
                textures,
                bind_group,
            });
        }

        self.planes.as_ref().expect("just made")
    }

    fn upload(&mut self, frame: &voice_engine::VideoFrame) {
        let (width, height) = (frame.width, frame.height);
        let (cw, ch) = (width.div_ceil(2), height.div_ceil(2));
        let queue = self.queue.clone();
        let planes = self.planes_for(width, height);
        let sizes = [(width, height), (cw, ch), (cw, ch)];
        let mut offset = 0usize;

        for (texture, (w, h)) in planes.textures.iter().zip(sizes) {
            let len = (w * h) as usize;

            queue.write_texture(
                texture.as_image_copy(),
                &frame.data[offset..offset + len],
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(w),
                    rows_per_image: Some(h),
                },
                wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
            );
            offset += len;
        }
    }

    /// converts the current planes into the output texture
    fn convert(&self) {
        let (Some(planes), Some(output)) = (&self.planes, &self.output) else {
            return;
        };
        let view = output.texture.create_view(&Default::default());
        let mut encoder = self.device.create_command_encoder(&Default::default());

        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("i420 to rgba"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });

            // letterbox: the largest area with the frame's aspect ratio, centred, the rest
            // left black, so a window of any shape shows the picture unstretched
            let scale = (output.width as f32 / planes.width as f32)
                .min(output.height as f32 / planes.height as f32);
            let (w, h) = (planes.width as f32 * scale, planes.height as f32 * scale);

            pass.set_viewport(
                (output.width as f32 - w) / 2.0,
                (output.height as f32 - h) / 2.0,
                w,
                h,
                0.0,
                1.0,
            );
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &planes.bind_group, &[]);
            pass.draw(0..3, 0..1);
        }

        self.queue.submit([encoder.finish()]);
    }
}

impl<F: Fn() -> Option<Arc<VideoFrame>> + 'static> CustomPaintSource for VideoSource<F> {
    fn resume(&mut self, device_handle: &DeviceHandle) {
        self.gpu = Some(Gpu::new(device_handle));
        self.last_frame = Weak::new();
    }

    fn suspend(&mut self) {
        self.gpu = None;
    }

    fn render(
        &mut self,
        mut ctx: CustomPaintCtx<'_>,
        width: u32,
        height: u32,
        _scale: f64,
    ) -> Option<TextureHandle> {
        let gpu = self.gpu.as_mut()?;

        if width == 0 || height == 0 {
            return None;
        }

        let frame = (self.latest_frame)()?;
        let started = self.stats.as_ref().map(|_| Instant::now());
        let new_frame = !std::ptr::eq(self.last_frame.as_ptr(), Arc::as_ptr(&frame));
        let mut changed = new_frame;

        if new_frame {
            gpu.upload(&frame);
            self.last_frame = Arc::downgrade(&frame);
        }

        if gpu
            .output
            .as_ref()
            .is_none_or(|output| output.width != width || output.height != height)
        {
            let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("video"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::COPY_SRC
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });

            if let Some(old) = gpu.output.take() {
                ctx.unregister_texture(old.handle);
            }

            let handle = ctx.register_texture(texture.clone());

            gpu.output = Some(Output {
                width,
                height,
                texture,
                handle,
            });
            changed = true;
        }

        if changed {
            gpu.convert();
        }

        if let (Some(stats), Some(started)) = (&mut self.stats, started) {
            if new_frame {
                stats.shown += 1;
                stats.receive_to_submit += frame.received_at.elapsed();
                if let Some(previous) = stats.previous_sequence.replace(frame.sequence) {
                    stats.skipped += frame.sequence.saturating_sub(previous + 1);
                }
            }
            stats.paints += 1;
            stats.upload_submit_cpu += started.elapsed();

            if stats.since.elapsed() >= Duration::from_secs(1) {
                println!(
                    "display: size {}x{}, canvas {width}x{height}, shown_fps {:.1}, skipped {}, paints {}, receive_to_submit_ms {:.2}, upload_submit_cpu_ms {:.2}",
                    frame.width,
                    frame.height,
                    f64::from(stats.shown) / stats.since.elapsed().as_secs_f64(),
                    stats.skipped,
                    stats.paints,
                    stats.receive_to_submit.as_secs_f64() * 1000.0 / f64::from(stats.shown.max(1)),
                    stats.upload_submit_cpu.as_secs_f64() * 1000.0 / f64::from(stats.paints)
                );
                *stats = Stats {
                    previous_sequence: stats.previous_sequence,
                    ..Stats::new()
                };
            }
        }

        gpu.output.as_ref().map(|output| output.handle.clone())
    }
}
