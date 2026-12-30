//! Minimal wgpu renderer: one render pass, one vertex buffer, no MSAA/depth/
//! post-processing. The surface asks for a non-vsync present mode so the client
//! is not frame-capped by the compositor.

use std::sync::Arc;

use anyhow::{anyhow, Context, Result};
use winit::window::Window;

use crate::pacing::PacingMode;
use crate::scene::{Scene, SkinVertex, Vertex};
use crate::skin::SkinAtlas;

const INITIAL_VERTEX_CAPACITY: usize = 16_384;
const INITIAL_SKIN_VERTEX_CAPACITY: usize = 8_192;

pub struct Renderer {
    /// Black overlay strength for screen transitions.
    pub fade: f32,
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    available_present_modes: Vec<wgpu::PresentMode>,
    pipeline: wgpu::RenderPipeline,
    vertex_buffer: wgpu::Buffer,
    vertex_capacity: usize,
    skin_pipeline: Option<wgpu::RenderPipeline>,
    skin_bind_group: Option<wgpu::BindGroup>,
    skin_vertex_buffer: Option<wgpu::Buffer>,
    skin_vertex_capacity: usize,
    gameplay_skin_pipeline: Option<wgpu::RenderPipeline>,
    gameplay_skin_bind_group: Option<wgpu::BindGroup>,
    results_atlas_active: bool,
    ui_pipeline: Option<wgpu::RenderPipeline>,
    ui_bind_group: Option<wgpu::BindGroup>,
    ui_vertex_buffer: Option<wgpu::Buffer>,
    ui_vertex_capacity: usize,
    ui_foreground_buffer: Option<wgpu::Buffer>,
    ui_foreground_capacity: usize,
}

impl Renderer {
    pub fn new(
        window: Arc<Window>,
        skin_atlas: Option<SkinAtlas>,
        pacing: PacingMode,
        uncapped: bool,
    ) -> Result<Self> {
        let size = window.inner_size();
        let width = size.width.max(1);
        let height = size.height.max(1);

        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::PRIMARY,
            ..Default::default()
        });
        let surface = instance.create_surface(window)?;

        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
        }))
        .ok_or_else(|| anyhow!("no compatible graphics adapter"))?;

        let (device, queue) = pollster::block_on(adapter.request_device(
            &wgpu::DeviceDescriptor {
                label: Some("OZtapM"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::default(),
            },
            None,
        ))
        .context("create graphics device")?;

        let capabilities = surface.get_capabilities(&adapter);
        let format = capabilities
            .formats
            .iter()
            .copied()
            .find(|format| format.is_srgb())
            .or_else(|| capabilities.formats.first().copied())
            .ok_or_else(|| anyhow!("surface has no supported texture format"))?;

        let present_mode =
            choose_present_mode(&capabilities.present_modes, pacing, uncapped);

        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width,
            height,
            present_mode,
            alpha_mode: capabilities
                .alpha_modes
                .first()
                .copied()
                .unwrap_or(wgpu::CompositeAlphaMode::Auto),
            view_formats: Vec::new(),
            // Keep the present queue shallow. One in-flight frame is enough for
            // a fast two-dimensional scene and reduces latency.
            desired_maximum_frame_latency: 1,
        };
        surface.configure(&device, &config);

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("OZtapM 2D shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shader.wgsl").into()),
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("OZtapM pipeline layout"),
            bind_group_layouts: &[],
            push_constant_ranges: &[],
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("OZtapM 2D pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: "vs_main",
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[Vertex::layout()],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                unclipped_depth: false,
                polygon_mode: wgpu::PolygonMode::Fill,
                conservative: false,
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: "fs_main",
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview: None,
        });

        let vertex_capacity = INITIAL_VERTEX_CAPACITY;
        let vertex_buffer = create_vertex_buffer::<Vertex>(&device, vertex_capacity);

        let (skin_pipeline, skin_bind_group, skin_vertex_buffer, skin_vertex_capacity) =
            match skin_atlas {
                Some(atlas) => {
                    let skin_vertex_capacity = INITIAL_SKIN_VERTEX_CAPACITY;
                    let skin_vertex_buffer =
                        create_vertex_buffer::<SkinVertex>(&device, skin_vertex_capacity);
                    let (skin_pipeline, skin_bind_group) =
                        create_skin_resources(&device, &queue, format, atlas)?;
                    (
                        Some(skin_pipeline),
                        Some(skin_bind_group),
                        Some(skin_vertex_buffer),
                        skin_vertex_capacity,
                    )
                }
                None => (None, None, None, 0),
            };

        Ok(Self {
            fade: 0.0,
            surface,
            device,
            queue,
            config,
            available_present_modes: capabilities.present_modes.clone(),
            pipeline,
            vertex_buffer,
            vertex_capacity,
            skin_pipeline,
            skin_bind_group,
            skin_vertex_buffer,
            skin_vertex_capacity,
            gameplay_skin_pipeline: None,
            gameplay_skin_bind_group: None,
            results_atlas_active: false,
            ui_pipeline: None,
            ui_bind_group: None,
            ui_vertex_buffer: None,
            ui_vertex_capacity: 0,
            ui_foreground_buffer: None,
            ui_foreground_capacity: 0,
        })
    }

    /// Swap the textured pipeline to a results-only atlas. The gameplay atlas
    /// is retained so a retry can restore it without re-decoding skin images.
    pub fn set_results_atlas(&mut self, atlas: SkinAtlas) -> Result<()> {
        if !self.results_atlas_active {
            self.gameplay_skin_pipeline = self.skin_pipeline.take();
            self.gameplay_skin_bind_group = self.skin_bind_group.take();
            self.results_atlas_active = true;
        }

        let (pipeline, bind_group) =
            create_skin_resources(&self.device, &self.queue, self.config.format, atlas)?;
        self.skin_pipeline = Some(pipeline);
        self.skin_bind_group = Some(bind_group);
        Ok(())
    }

    pub fn clear_results_atlas(&mut self) {
        if !self.results_atlas_active {
            return;
        }

        self.skin_pipeline = self.gameplay_skin_pipeline.take();
        self.skin_bind_group = self.gameplay_skin_bind_group.take();
        self.results_atlas_active = false;
    }

    /// Replace the gameplay skin atlas after loading a song with a different
    /// key count. Results atlases are kept separate; clear them first.
    pub fn set_gameplay_atlas(&mut self, atlas: SkinAtlas) -> Result<()> {
        let (pipeline, bind_group) =
            create_skin_resources(&self.device, &self.queue, self.config.format, atlas)?;
        if self.skin_vertex_buffer.is_none() {
            self.skin_vertex_capacity = INITIAL_SKIN_VERTEX_CAPACITY;
            self.skin_vertex_buffer = Some(create_vertex_buffer::<SkinVertex>(
                &self.device,
                self.skin_vertex_capacity,
            ));
        }

        if self.results_atlas_active {
            self.gameplay_skin_pipeline = Some(pipeline);
            self.gameplay_skin_bind_group = Some(bind_group);
        } else {
            self.skin_pipeline = Some(pipeline);
            self.skin_bind_group = Some(bind_group);
        }
        Ok(())
    }

    /// Replace the UI atlas used for menu screens, gameplay backgrounds, and
    /// the pause overlay. This atlas is independent of the gameplay skin atlas,
    /// so a background/pause layer can be composed around the playfield.
    pub fn set_ui_atlas(&mut self, atlas: SkinAtlas) -> Result<()> {
        let (pipeline, bind_group) =
            create_skin_resources(&self.device, &self.queue, self.config.format, atlas)?;
        self.ui_pipeline = Some(pipeline);
        self.ui_bind_group = Some(bind_group);
        if self.ui_vertex_buffer.is_none() {
            self.ui_vertex_capacity = INITIAL_SKIN_VERTEX_CAPACITY;
            self.ui_vertex_buffer = Some(create_vertex_buffer::<SkinVertex>(
                &self.device,
                self.ui_vertex_capacity,
            ));
        }
        if self.ui_foreground_buffer.is_none() {
            self.ui_foreground_capacity = INITIAL_SKIN_VERTEX_CAPACITY;
            self.ui_foreground_buffer = Some(create_vertex_buffer::<SkinVertex>(
                &self.device,
                self.ui_foreground_capacity,
            ));
        }
        Ok(())
    }

    /// Re-select the present mode after a pacing or frame-cap change. An
    /// unlimited cap always selects an unlocked immediate mode, even if a
    /// display-synchronised pacing mode was saved alongside it.
    pub fn set_pacing(&mut self, pacing: PacingMode, uncapped: bool) -> Result<()> {
        let present_mode = choose_present_mode(&self.available_present_modes, pacing, uncapped);
        if present_mode != self.config.present_mode {
            self.config.present_mode = present_mode;
            self.surface.configure(&self.device, &self.config);
        }
        Ok(())
    }

    pub fn size(&self) -> (u32, u32) {
        (self.config.width, self.config.height)
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }

        if self.config.width == width && self.config.height == height {
            return;
        }

        self.config.width = width;
        self.config.height = height;
        self.surface.configure(&self.device, &self.config);
    }

    pub fn render_scene(&mut self, scene: &Scene) -> Result<()> {
        let required_vertices = scene.colored.len();
        let required_skin_vertices = scene.textured.len();

        if required_vertices > self.vertex_capacity {
            self.vertex_capacity = required_vertices.next_power_of_two();
            self.vertex_buffer = create_vertex_buffer::<Vertex>(&self.device, self.vertex_capacity);
        }

        if !scene.colored.is_empty() {
            self.queue
                .write_buffer(&self.vertex_buffer, 0, bytemuck::cast_slice(&scene.colored));
        }

        if required_skin_vertices > self.skin_vertex_capacity {
            self.skin_vertex_capacity = required_skin_vertices.next_power_of_two();
            self.skin_vertex_buffer = Some(create_vertex_buffer::<SkinVertex>(
                &self.device,
                self.skin_vertex_capacity,
            ));
        }

        if required_skin_vertices > 0 {
            if let Some(buffer) = &self.skin_vertex_buffer {
                self.queue
                    .write_buffer(buffer, 0, bytemuck::cast_slice(&scene.textured));
            }
        }

        let frame = match self.surface.get_current_texture() {
            Ok(frame) => frame,
            Err(wgpu::SurfaceError::Outdated | wgpu::SurfaceError::Lost) => {
                self.surface.configure(&self.device, &self.config);
                self.surface
                    .get_current_texture()
                    .context("acquire surface texture after reconfigure")?
            }
            Err(error) => return Err(error.into()),
        };

        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("OZtapM frame encoder"),
            });

        {
            let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("OZtapM frame pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.015,
                            g: 0.017,
                            b: 0.022,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });

            if required_vertices > 0 {
                render_pass.set_pipeline(&self.pipeline);
                render_pass.set_vertex_buffer(0, self.vertex_buffer.slice(..));
                render_pass.draw(0..required_vertices as u32, 0..1);
            }

            if required_skin_vertices > 0 {
                if let (Some(pipeline), Some(bind_group), Some(buffer)) = (
                    &self.skin_pipeline,
                    &self.skin_bind_group,
                    &self.skin_vertex_buffer,
                ) {
                    render_pass.set_pipeline(pipeline);
                    render_pass.set_bind_group(0, bind_group, &[]);
                    render_pass.set_vertex_buffer(0, buffer.slice(..));
                    render_pass.draw(0..required_skin_vertices as u32, 0..1);
                }
            }
        }

        self.queue.submit(Some(encoder.finish()));
        frame.present();

        Ok(())
    }

    /// Compose optional UI background, the gameplay scene, and an optional UI
    /// foreground (pause overlay). Each layer uses its own atlas: the gameplay
    /// scene uses the skin atlas, while menu/background/pause art uses the UI
    /// atlas. Passes after the first load the existing colour buffer.
    pub fn render_layered(
        &mut self,
        background: Option<&Scene>,
        gameplay: Option<&Scene>,
        foreground: Option<&Scene>,
    ) -> Result<()> {
        let mut gameplay_colored = 0usize;
        let mut gameplay_textured = 0usize;
        if let Some(scene) = gameplay {
            gameplay_colored = scene.colored.len();
            gameplay_textured = scene.textured.len();

            if gameplay_colored > self.vertex_capacity {
                self.vertex_capacity = gameplay_colored.next_power_of_two();
                self.vertex_buffer =
                    create_vertex_buffer::<Vertex>(&self.device, self.vertex_capacity);
            }
            if gameplay_colored > 0 {
                self.queue.write_buffer(
                    &self.vertex_buffer,
                    0,
                    bytemuck::cast_slice(&scene.colored),
                );
            }

            if gameplay_textured > self.skin_vertex_capacity {
                self.skin_vertex_capacity = gameplay_textured.next_power_of_two();
                self.skin_vertex_buffer = Some(create_vertex_buffer::<SkinVertex>(
                    &self.device,
                    self.skin_vertex_capacity,
                ));
            }
            if gameplay_textured > 0 {
                if let Some(buffer) = &self.skin_vertex_buffer {
                    self.queue.write_buffer(
                        buffer,
                        0,
                        bytemuck::cast_slice(&scene.textured),
                    );
                }
            }
        }

        let background_vertices = background.map_or(0, |scene| scene.textured.len());
        if background_vertices > self.ui_vertex_capacity {
            self.ui_vertex_capacity = background_vertices.next_power_of_two();
            self.ui_vertex_buffer = Some(create_vertex_buffer::<SkinVertex>(
                &self.device,
                self.ui_vertex_capacity,
            ));
        }
        if background_vertices > 0 {
            if let (Some(scene), Some(buffer)) = (background, &self.ui_vertex_buffer) {
                self.queue
                    .write_buffer(buffer, 0, bytemuck::cast_slice(&scene.textured));
            }
        }

        let foreground_vertices = foreground.map_or(0, |scene| scene.textured.len());
        if foreground_vertices > self.ui_foreground_capacity {
            self.ui_foreground_capacity = foreground_vertices.next_power_of_two();
            self.ui_foreground_buffer = Some(create_vertex_buffer::<SkinVertex>(
                &self.device,
                self.ui_foreground_capacity,
            ));
        }
        if foreground_vertices > 0 {
            if let (Some(scene), Some(buffer)) = (foreground, &self.ui_foreground_buffer) {
                self.queue
                    .write_buffer(buffer, 0, bytemuck::cast_slice(&scene.textured));
            }
        }

        let frame = match self.surface.get_current_texture() {
            Ok(frame) => frame,
            Err(wgpu::SurfaceError::Outdated | wgpu::SurfaceError::Lost) => {
                self.surface.configure(&self.device, &self.config);
                self.surface
                    .get_current_texture()
                    .context("acquire surface texture after reconfigure")?
            }
            Err(error) => return Err(error.into()),
        };
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("OZtapM composed frame encoder"),
            });

        let clear = || wgpu::LoadOp::Clear(wgpu::Color {
            r: 0.015,
            g: 0.017,
            b: 0.022,
            a: 1.0,
        });
        let mut first = true;

        let ui_ready = self.ui_pipeline.is_some()
            && self.ui_bind_group.is_some()
            && self.ui_vertex_buffer.is_some();
        if ui_ready && background_vertices > 0 {
            let pipeline = self.ui_pipeline.as_ref().unwrap();
            let bind_group = self.ui_bind_group.as_ref().unwrap();
            let buffer = self.ui_vertex_buffer.as_ref().unwrap();
            let mut pass = begin_render_pass(
                &mut encoder,
                &view,
                if first { clear() } else { wgpu::LoadOp::Load },
            );
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, bind_group, &[]);
            pass.set_vertex_buffer(0, buffer.slice(..));
            pass.draw(0..background_vertices as u32, 0..1);
            first = false;
        }

        if gameplay_colored > 0 || gameplay_textured > 0 {
            let mut pass = begin_render_pass(
                &mut encoder,
                &view,
                if first { clear() } else { wgpu::LoadOp::Load },
            );
            if gameplay_colored > 0 {
                pass.set_pipeline(&self.pipeline);
                pass.set_vertex_buffer(0, self.vertex_buffer.slice(..));
                pass.draw(0..gameplay_colored as u32, 0..1);
            }
            if gameplay_textured > 0 {
                if let (Some(pipeline), Some(bind_group), Some(buffer)) = (
                    &self.skin_pipeline,
                    &self.skin_bind_group,
                    &self.skin_vertex_buffer,
                ) {
                    pass.set_pipeline(pipeline);
                    pass.set_bind_group(0, bind_group, &[]);
                    pass.set_vertex_buffer(0, buffer.slice(..));
                    pass.draw(0..gameplay_textured as u32, 0..1);
                }
            }
            first = false;
        }

        if ui_ready && foreground_vertices > 0 {
            let pipeline = self.ui_pipeline.as_ref().unwrap();
            let bind_group = self.ui_bind_group.as_ref().unwrap();
            let buffer = self.ui_foreground_buffer.as_ref().unwrap();
            let mut pass = begin_render_pass(
                &mut encoder,
                &view,
                if first { clear() } else { wgpu::LoadOp::Load },
            );
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, bind_group, &[]);
            pass.set_vertex_buffer(0, buffer.slice(..));
            pass.draw(0..foreground_vertices as u32, 0..1);
            first = false;
        }

        if first {
            let _pass = begin_render_pass(&mut encoder, &view, clear());
        }

        // The fade is a black quad over the finished picture, in the same frame.
        if self.fade > 0.0 {
            let color = [0.0, 0.0, 0.0, self.fade.min(1.0)];
            let quad = [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]]
                .map(|position| Vertex { position, color });
            let buffer = create_vertex_buffer::<Vertex>(&self.device, quad.len());
            self.queue.write_buffer(&buffer, 0, bytemuck::cast_slice(&quad));
            let mut pass = begin_render_pass(&mut encoder, &view, wgpu::LoadOp::Load);
            pass.set_pipeline(&self.pipeline);
            pass.set_vertex_buffer(0, buffer.slice(..));
            pass.draw(0..quad.len() as u32, 0..1);
        }

        self.queue.submit(Some(encoder.finish()));
        frame.present();
        Ok(())
    }
}

/// Pick a supported present mode. `uncapped` has priority: the explicit
/// unlimited option must never silently become VSync or mailbox-throttled.
fn choose_present_mode(
    available: &[wgpu::PresentMode],
    pacing: PacingMode,
    uncapped: bool,
) -> wgpu::PresentMode {
    let has = |mode: wgpu::PresentMode| available.contains(&mode);

    if uncapped {
        return if has(wgpu::PresentMode::Immediate) {
            wgpu::PresentMode::Immediate
        } else if has(wgpu::PresentMode::Mailbox) {
            wgpu::PresentMode::Mailbox
        } else {
            wgpu::PresentMode::AutoNoVsync
        };
    }

    match pacing {
        PacingMode::Vsync => {
            if has(wgpu::PresentMode::Fifo) {
                wgpu::PresentMode::Fifo
            } else if has(wgpu::PresentMode::AutoVsync) {
                wgpu::PresentMode::AutoVsync
            } else if has(wgpu::PresentMode::Immediate) {
                wgpu::PresentMode::Immediate
            } else {
                wgpu::PresentMode::Fifo
            }
        }
        PacingMode::Mailbox => {
            if has(wgpu::PresentMode::Mailbox) {
                wgpu::PresentMode::Mailbox
            } else if has(wgpu::PresentMode::Immediate) {
                wgpu::PresentMode::Immediate
            } else {
                wgpu::PresentMode::AutoNoVsync
            }
        }
        PacingMode::LowLatency => {
            if has(wgpu::PresentMode::Immediate) {
                wgpu::PresentMode::Immediate
            } else if has(wgpu::PresentMode::Mailbox) {
                wgpu::PresentMode::Mailbox
            } else {
                wgpu::PresentMode::AutoNoVsync
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn present_mode_selection_respects_uncapped_and_pacing() {
        let all = [
            wgpu::PresentMode::Fifo,
            wgpu::PresentMode::Mailbox,
            wgpu::PresentMode::Immediate,
        ];
        assert_eq!(
            choose_present_mode(&all, PacingMode::Vsync, true),
            wgpu::PresentMode::Immediate
        );
        assert_eq!(
            choose_present_mode(&all, PacingMode::Vsync, false),
            wgpu::PresentMode::Fifo
        );
        assert_eq!(
            choose_present_mode(&all, PacingMode::Mailbox, false),
            wgpu::PresentMode::Mailbox
        );
        assert_eq!(
            choose_present_mode(&all, PacingMode::LowLatency, false),
            wgpu::PresentMode::Immediate
        );
    }
}

fn begin_render_pass<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    view: &'a wgpu::TextureView,
    load: wgpu::LoadOp<wgpu::Color>,
) -> wgpu::RenderPass<'a> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("OZtapM composed pass"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            resolve_target: None,
            ops: wgpu::Operations {
                load,
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
    })
}

fn create_vertex_buffer<T>(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("OZtapM scene vertices"),
        size: (capacity * std::mem::size_of::<T>()) as wgpu::BufferAddress,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn create_skin_resources(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    format: wgpu::TextureFormat,
    atlas: SkinAtlas,
) -> Result<(wgpu::RenderPipeline, wgpu::BindGroup)> {
    let width = atlas.width.max(1);
    let height = atlas.height.max(1);
    let size = wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    };

    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("OZtapM skin atlas"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });

    let bytes_per_row = width * 4;
    queue.write_texture(
        wgpu::ImageCopyTexture {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        &atlas.pixels,
        wgpu::ImageDataLayout {
            offset: 0,
            bytes_per_row: Some(bytes_per_row),
            rows_per_image: Some(height),
        },
        size,
    );

    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("OZtapM skin sampler"),
        address_mode_u: wgpu::AddressMode::ClampToEdge,
        address_mode_v: wgpu::AddressMode::ClampToEdge,
        address_mode_w: wgpu::AddressMode::ClampToEdge,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        mipmap_filter: wgpu::FilterMode::Nearest,
        ..Default::default()
    });

    let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("OZtapM skin bind group layout"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ],
    });

    let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("OZtapM skin bind group"),
        layout: &bind_group_layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(&sampler),
            },
        ],
    });

    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("OZtapM skin shader"),
        source: wgpu::ShaderSource::Wgsl(include_str!("skin.wgsl").into()),
    });

    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("OZtapM skin pipeline layout"),
        bind_group_layouts: &[&bind_group_layout],
        push_constant_ranges: &[],
    });

    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("OZtapM skin pipeline"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: "vs_main",
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[SkinVertex::layout()],
        },
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            strip_index_format: None,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: None,
            unclipped_depth: false,
            polygon_mode: wgpu::PolygonMode::Fill,
            conservative: false,
        },
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: "fs_main",
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview: None,
    });

    Ok((pipeline, bind_group))
}
