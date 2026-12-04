//! Showing the pictures with the GPU.
//!
//! Each new picture is uploaded as it came from the device (NV12, YUY2 or
//! BGRX: no conversion on the CPU) and a first pass turns it into colour at
//! its own size. The second pass draws that colour picture into the window,
//! scaled smoothly. Both happen inside egui's own frame, so a picture is on
//! screen in the very frame that follows its arrival.

use std::sync::Arc;

use eframe::egui;
use eframe::egui_wgpu::{self, wgpu};
use eframe::egui_wgpu::wgpu::util::DeviceExt;

use sharkviewer::frame::{Frame, FrameSlot, Layout};

const FULLSCREEN_TRIANGLE: &str = r#"
struct VsOut {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs(@builtin(vertex_index) index: u32) -> VsOut {
    let uv = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    var out: VsOut;
    out.position = vec4<f32>(uv * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0), 0.0, 1.0);
    out.uv = uv;
    return out;
}
"#;

/// From the device's values to colour, pixel by pixel at the picture's size.
const CONVERT: &str = r#"
struct Params {
    pixels: u32,      // 0 NV12, 1 YUY2, 2 BGRX
    full_range: u32,  // 1: 0–255; 0: 16–235
    bt709: u32,       // 1: BT.709; 0: BT.601
    _pad: u32,
};

@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var plane_a: texture_2d<f32>;
@group(0) @binding(2) var plane_b: texture_2d<f32>;

@fragment
fn fs(in: VsOut) -> @location(0) vec4<f32> {
    let p = vec2<u32>(u32(in.position.x), u32(in.position.y));
    if params.pixels == 2u {
        return vec4<f32>(textureLoad(plane_a, p, 0).rgb, 1.0);
    }
    var luma: f32;
    var chroma: vec2<f32>;
    if params.pixels == 0u {
        luma = textureLoad(plane_a, p, 0).r;
        chroma = textureLoad(plane_b, p / 2u, 0).rg;
    } else {
        // Each texel holds two pixels: Y0 U Y1 V.
        let pair = textureLoad(plane_a, vec2<u32>(p.x / 2u, p.y), 0);
        luma = select(pair.r, pair.b, (p.x & 1u) == 1u);
        chroma = vec2<f32>(pair.g, pair.a);
    }
    var y: f32;
    var c: vec2<f32>;
    if params.full_range == 1u {
        y = luma;
        c = chroma - vec2<f32>(128.0 / 255.0);
    } else {
        y = (luma * 255.0 - 16.0) / 219.0;
        c = (chroma * 255.0 - vec2<f32>(128.0)) / 224.0;
    }
    var rgb: vec3<f32>;
    if params.bt709 == 1u {
        rgb = vec3<f32>(y + 1.5748 * c.y, y - 0.1873 * c.x - 0.4681 * c.y, y + 1.8556 * c.x);
    } else {
        rgb = vec3<f32>(y + 1.402 * c.y, y - 0.344136 * c.x - 0.714136 * c.y, y + 1.772 * c.x);
    }
    return vec4<f32>(clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}
"#;

/// The colour picture into the window. `LINEARIZE` is replaced by `true`
/// when the window's surface expects linear values (an sRGB format).
const DISPLAY: &str = r#"
@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var picture_sampler: sampler;

const LINEARIZE: bool = LINEARIZE_VALUE;

fn to_linear(c: vec3<f32>) -> vec3<f32> {
    let low = c / 12.92;
    let high = pow((c + vec3<f32>(0.055)) / 1.055, vec3<f32>(2.4));
    return select(high, low, c <= vec3<f32>(0.04045));
}

@fragment
fn fs(in: VsOut) -> @location(0) vec4<f32> {
    var rgb = textureSample(picture, picture_sampler, in.uv).rgb;
    if LINEARIZE {
        rgb = to_linear(rgb);
    }
    return vec4<f32>(rgb, 1.0);
}
"#;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    pixels: u32,
    full_range: u32,
    bt709: u32,
    _pad: u32,
}

/// The planes of the picture as uploaded, for one size and layout.
struct Planes {
    layout: Layout,
    width: u32,
    height: u32,
    a: wgpu::Texture,
    b: Option<wgpu::Texture>,
    bind_group: wgpu::BindGroup,
}

/// The colour picture, ready to be drawn.
struct Picture {
    view: wgpu::TextureView,
    bind_group: wgpu::BindGroup,
}

/// Everything on the GPU, kept among egui's callback resources.
pub struct VideoGpu {
    convert_pipeline: wgpu::RenderPipeline,
    convert_layout: wgpu::BindGroupLayout,
    display_pipeline: wgpu::RenderPipeline,
    display_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    params: wgpu::Buffer,
    planes: Option<Planes>,
    picture: Option<Picture>,
}

fn texture_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

fn pipeline(
    device: &wgpu::Device,
    label: &str,
    source: &str,
    layout: &wgpu::BindGroupLayout,
    format: wgpu::TextureFormat,
) -> wgpu::RenderPipeline {
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(format!("{FULLSCREEN_TRIANGLE}\n{source}").into()),
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(label),
        bind_group_layouts: &[Some(layout)],
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// Where the colour picture lives between the two passes.
const PICTURE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

impl VideoGpu {
    /// Prepares the GPU side and leaves it among egui's resources.
    pub fn install(render_state: &egui_wgpu::RenderState) {
        let device = &render_state.device;
        let convert_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sharkviewer convertir"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
                texture_entry(1),
                texture_entry(2),
            ],
        });
        let display_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sharkviewer mostrar"),
            entries: &[
                texture_entry(0),
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let linearize = render_state.target_format.is_srgb();
        let display_source = DISPLAY.replace("LINEARIZE_VALUE", if linearize { "true" } else { "false" });
        let gpu = VideoGpu {
            convert_pipeline: pipeline(device, "sharkviewer convertir", CONVERT, &convert_layout, PICTURE_FORMAT),
            display_pipeline: pipeline(device, "sharkviewer mostrar", &display_source, &display_layout, render_state.target_format),
            convert_layout,
            display_layout,
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("sharkviewer suave"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            params: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("sharkviewer parámetros"),
                contents: bytemuck::bytes_of(&Params { pixels: 0, full_range: 0, bt709: 1, _pad: 0 }),
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            }),
            planes: None,
            picture: None,
        };
        render_state.renderer.write().callback_resources.insert(gpu);
    }

    fn plane(device: &wgpu::Device, width: u32, height: u32, format: wgpu::TextureFormat) -> wgpu::Texture {
        device.create_texture(&wgpu::TextureDescriptor {
            label: Some("sharkviewer plano"),
            size: wgpu::Extent3d { width: width.max(1), height: height.max(1), depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        })
    }

    /// The planes for a picture like `frame`, made anew when size or layout change.
    fn planes_for(&mut self, device: &wgpu::Device, frame: &Frame) {
        if self.planes.as_ref().is_some_and(|p| p.layout == frame.layout && p.width == frame.width && p.height == frame.height) {
            return;
        }
        let (width, height) = (frame.width, frame.height);
        let (a, b) = match frame.layout {
            Layout::Nv12 => (
                Self::plane(device, width, height, wgpu::TextureFormat::R8Unorm),
                Some(Self::plane(device, width / 2, height.div_ceil(2), wgpu::TextureFormat::Rg8Unorm)),
            ),
            Layout::Yuy2 => (Self::plane(device, width / 2, height, wgpu::TextureFormat::Rgba8Unorm), None),
            Layout::Bgrx => (Self::plane(device, width, height, wgpu::TextureFormat::Bgra8Unorm), None),
        };
        let view_a = a.create_view(&Default::default());
        let view_b = b.as_ref().map_or_else(|| a.create_view(&Default::default()), |b| b.create_view(&Default::default()));
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sharkviewer planos"),
            layout: &self.convert_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.params.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&view_a) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&view_b) },
            ],
        });
        self.planes = Some(Planes { layout: frame.layout, width, height, a, b, bind_group });

        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("sharkviewer imagen"),
            size: wgpu::Extent3d { width: width.max(1), height: height.max(1), depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: PICTURE_FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sharkviewer imagen"),
            layout: &self.display_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
            ],
        });
        self.picture = Some(Picture { view, bind_group });
    }

    fn write_plane(queue: &wgpu::Queue, texture: &wgpu::Texture, data: &[u8], bytes_per_row: u32) {
        let size = texture.size();
        queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            data,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(bytes_per_row), rows_per_image: Some(size.height) },
            size,
        );
    }

    /// Uploads `frame` and turns it into colour.
    fn upload(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, frame: &Frame) {
        if frame.width < 2 || frame.height < 2 || frame.data.len() < frame.layout.size(frame.width, frame.height) {
            return;
        }
        self.planes_for(device, frame);
        let (Some(planes), Some(picture)) = (&self.planes, &self.picture) else { return };
        let (width, height) = (frame.width as usize, frame.height as usize);
        match frame.layout {
            Layout::Nv12 => {
                Self::write_plane(queue, &planes.a, &frame.data[..width * height], width as u32);
                if let Some(b) = &planes.b {
                    // Chroma rows are `width` bytes: width / 2 pairs of U and V.
                    let chroma = &frame.data[width * height..];
                    let rows = b.size().height as usize;
                    let used = (b.size().width as usize * 2).min(width);
                    if used == width {
                        Self::write_plane(queue, b, &chroma[..width * rows], width as u32);
                    } else {
                        // Odd width: the last byte of each row has no pair.
                        let packed: Vec<u8> = chroma.chunks(width).take(rows).flat_map(|row| row[..used].iter().copied()).collect();
                        Self::write_plane(queue, b, &packed, used as u32);
                    }
                }
            }
            Layout::Yuy2 => Self::write_plane(queue, &planes.a, &frame.data, (width / 2 * 4) as u32),
            Layout::Bgrx => Self::write_plane(queue, &planes.a, &frame.data, (width * 4) as u32),
        }
        let pixels = match frame.layout {
            Layout::Nv12 => 0,
            Layout::Yuy2 => 1,
            Layout::Bgrx => 2,
        };
        let params = Params { pixels, full_range: frame.colorimetry.full_range as u32, bt709: frame.colorimetry.bt709 as u32, _pad: 0 };
        queue.write_buffer(&self.params, 0, bytemuck::bytes_of(&params));

        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("sharkviewer convertir"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &picture.view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.convert_pipeline);
        pass.set_bind_group(0, &planes.bind_group, &[]);
        pass.draw(0..3, 0..1);
    }
}

/// Draws the newest picture in the rectangle it is given.
pub struct VideoCallback {
    pub slot: Arc<FrameSlot>,
}

impl egui_wgpu::CallbackTrait for VideoCallback {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        _screen: &egui_wgpu::ScreenDescriptor,
        encoder: &mut wgpu::CommandEncoder,
        resources: &mut egui_wgpu::CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        if let (Some(frame), Some(gpu)) = (self.slot.take(), resources.get_mut::<VideoGpu>()) {
            gpu.upload(device, queue, encoder, &frame);
            self.slot.recycle(frame.data);
        }
        Vec::new()
    }

    fn paint(&self, _info: egui::PaintCallbackInfo, pass: &mut wgpu::RenderPass<'static>, resources: &egui_wgpu::CallbackResources) {
        let Some(gpu) = resources.get::<VideoGpu>() else { return };
        let Some(picture) = &gpu.picture else { return };
        pass.set_pipeline(&gpu.display_pipeline);
        pass.set_bind_group(0, &picture.bind_group, &[]);
        pass.draw(0..3, 0..1);
    }
}

