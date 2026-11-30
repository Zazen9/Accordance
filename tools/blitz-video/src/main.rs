//! Prototype B step 3, option d: a remote webcam or screen share drawn by Dioxus's native
//! renderer (Blitz) as a GPU texture. Each new decoded frame's three I420 planes are
//! uploaded to the GPU once and converted to RGB by a shader straight into a texture the
//! size of the `<canvas>`, which Vello composites into the page. No webview, no copies
//! through a browser. Prints what it displayed once a second.
//!
//! `cargo run --release -p blitz-video -- [--account 1|2]`
//!
//! Something has to be sending: `tools/video-sender` or the React client.

use accordance_api::{ServerUrl, Session};
use dioxus::prelude::*;
use dioxus_native::{CustomPaintCtx, CustomPaintSource, DeviceHandle, TextureHandle, use_wgpu};
use std::{
    collections::HashMap,
    sync::OnceLock,
    time::{Duration, Instant},
};
use voice_engine::{AudioInput, AudioOutput, Voice, VoiceOptions};

/// the joined voice channel, for the paint source
static VOICE: OnceLock<Voice> = OnceLock::new();

fn dev_env() -> HashMap<String, String> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../dev-server.env.example");

    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| (key.trim().to_owned(), value.trim().to_owned()))
        .collect()
}

fn argument(name: &str) -> Option<String> {
    let args: Vec<String> = std::env::args().collect();

    args.iter()
        .position(|arg| arg == name)
        .and_then(|index| args.get(index + 1).cloned())
}

async fn join() -> Result<String, String> {
    let env = dev_env();
    let account = argument("--account").unwrap_or_else(|| "1".into());
    let server_url =
        std::env::var("ACCORDANCE_TEST_URL").unwrap_or_else(|_| env["ACCORDANCE_TEST_URL"].clone());
    let server = ServerUrl::parse(&server_url)?;
    let token = accordance_api::login(
        &server,
        &env[&format!("ACCORDANCE_TEST_IDENTITY_{account}")],
        &env[&format!("ACCORDANCE_TEST_PASSWORD_{account}")],
    )
    .await
    .map_err(|e| e.to_string())?;
    let session = Session::connect(&server, &token)
        .await
        .map_err(|e| e.to_string())?;
    let handshake = session.handshake().await.map_err(|e| e.to_string())?;
    let joined = session
        .join_server(&handshake.handshake_hash, None)
        .await
        .map_err(|e| e.to_string())?;
    let channel = joined.voice_channels().next().ok_or("no voice channel")?;
    let voice = Voice::join(
        &session,
        channel.id,
        VoiceOptions {
            input: AudioInput::Tone {
                frequency_hz: 440.0,
            },
            output: AudioOutput::Silent,
            mic_muted: true,
            receive_video: true,
        },
    )
    .await
    .map_err(|e| e.to_string())?;

    let _ = VOICE.set(voice);

    Ok(format!("in \"{}\"", channel.name))
}

/// the newest frame of the first remote video
fn latest_frame() -> Option<std::sync::Arc<voice_engine::VideoFrame>> {
    let voice = VOICE.get()?;
    let video = voice
        .video()
        .into_iter()
        .max_by_key(|video| u64::from(video.width) * u64::from(video.height))?;

    voice.latest_frame(video.user_id, video.kind)
}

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
    paints: u32,
    upload_submit_cpu: Duration,
}

struct VideoSource {
    gpu: Option<Gpu>,
    last_sequence: u64,
    stats: Stats,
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

impl CustomPaintSource for VideoSource {
    fn resume(&mut self, device_handle: &DeviceHandle) {
        self.gpu = Some(Gpu::new(device_handle));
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

        let started = Instant::now();
        let mut changed = false;

        if let Some(frame) = latest_frame()
            && frame.sequence != self.last_sequence
        {
            gpu.upload(&frame);
            self.last_sequence = frame.sequence;
            self.stats.shown += 1;
            changed = true;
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

        self.stats.paints += 1;
        self.stats.upload_submit_cpu += started.elapsed();

        if self.stats.since.elapsed() >= Duration::from_secs(1) {
            let size = gpu
                .planes
                .as_ref()
                .map(|p| format!("{}x{}", p.width, p.height))
                .unwrap_or_else(|| "none".into());

            println!(
                "display: size {size}, canvas {width}x{height}, shown_fps {}, paints {}, \
                 upload_submit_cpu_ms {:.2}",
                self.stats.shown,
                self.stats.paints,
                self.stats.upload_submit_cpu.as_secs_f64() * 1000.0
                    / f64::from(self.stats.paints.max(1))
            );
            self.stats = Stats {
                since: Instant::now(),
                shown: 0,
                paints: 0,
                upload_submit_cpu: Duration::ZERO,
            };
        }

        gpu.output.as_ref().map(|output| output.handle.clone())
    }
}

fn main() {
    dioxus_native::launch(App);
}

#[component]
fn App() -> Element {
    let mut status = use_signal(|| "joining…".to_owned());
    // bumped when a new frame arrives, so Blitz paints again
    let mut sequence = use_signal(|| 0u64);
    let source = use_wgpu(|| VideoSource {
        gpu: None,
        last_sequence: 0,
        stats: Stats {
            since: Instant::now(),
            shown: 0,
            paints: 0,
            upload_submit_cpu: Duration::ZERO,
        },
    });

    use_future(move || async move {
        match join().await {
            Ok(text) => status.set(text),
            Err(error) => status.set(format!("could not join: {error}")),
        }
    });

    // asks for a repaint whenever the engine has a newer frame; a 4 ms check is well
    // under a frame at 60 fps and costs next to nothing
    use_future(move || async move {
        loop {
            tokio::time::sleep(Duration::from_millis(4)).await;

            if let Some(frame) = latest_frame()
                && frame.sequence != *sequence.peek()
            {
                sequence.set(frame.sequence);
            }
        }
    });

    rsx! {
        div { style: "background: #111; color: #ddd; font-family: sans-serif; padding: 8px;",
            p { "{status}, frame {sequence}" }
            canvas {
                "src": "{source}",
                "data-frame": "{sequence}",
                style: "width: calc(100vw - 16px); height: calc(100vh - 70px); display: block;",
            }
        }
    }
}
