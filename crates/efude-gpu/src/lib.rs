// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: 2026 Hakoniwa
//! WGPU dab compositing primitives. Canvas storage remains owned by the caller
//! so the UI can migrate from CPU rasterization incrementally.

mod cover;
pub use cover::GpuCover;
use std::borrow::Cow;
use std::sync::Mutex;

/// Builds one mip level from the level above it: each pixel is the mean of
/// the 2×2 pixels it covers, averaged in linear light.
const MIP_SHADER: &str = r#"
struct MipParams {
    origin: vec2<u32>,
    extent: vec2<u32>,
}
@group(0) @binding(0) var mip_source: texture_2d<f32>;
@group(0) @binding(1) var mip_target: texture_storage_2d<rgba8unorm, write>;
@group(0) @binding(2) var<uniform> params: MipParams;

fn to_linear(c: vec3<f32>) -> vec3<f32> {
    let low = c / 12.92;
    let high = pow((c + vec3<f32>(0.055)) / 1.055, vec3<f32>(2.4));
    return select(high, low, c <= vec3<f32>(0.04045));
}
fn to_srgb(c: vec3<f32>) -> vec3<f32> {
    let low = c * 12.92;
    let high = 1.055 * pow(c, vec3<f32>(1.0 / 2.4)) - vec3<f32>(0.055);
    return select(high, low, c <= vec3<f32>(0.0031308));
}

@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= params.extent.x || id.y >= params.extent.y) { return; }
    let p = params.origin + id.xy;
    let target_size = textureDimensions(mip_target);
    if (p.x >= target_size.x || p.y >= target_size.y) { return; }
    let last = textureDimensions(mip_source, 0) - vec2<u32>(1u);
    var sum = vec4<f32>(0.0);
    for (var dy = 0u; dy < 2u; dy += 1u) {
        for (var dx = 0u; dx < 2u; dx += 1u) {
            let c = textureLoad(mip_source, min(p * 2u + vec2<u32>(dx, dy), last), 0);
            sum += vec4<f32>(to_linear(c.rgb), c.a);
        }
    }
    let mean = sum * 0.25;
    textureStore(mip_target, p, vec4<f32>(to_srgb(mean.rgb), mean.a));
}
"#;

const COMPOSITE_SHADER: &str = r#"
struct LayerInfo {
    opacity: f32,
    blend_mode: u32,
    flags: u32,
    layer_color_packed: u32,
}
struct CompositeParams {
    origin: vec2<u32>,
    extent: vec2<u32>,
    // Square size of the transparency checkerboard (0: white backdrop).
    checker: u32,
    first_layer: u32,
    layer_count: u32,
    first_mask: u32,
}
@group(0) @binding(0) var<storage, read> layer_pixels: array<u32>;
@group(0) @binding(1) var<storage, read> layer_coverage: array<f32>;
@group(0) @binding(2) var<storage, read> layer_info: array<LayerInfo>;
@group(0) @binding(3) var output_texture: texture_storage_2d<rgba8unorm, write>;
@group(0) @binding(4) var<uniform> params: CompositeParams;
// The grey squares of the checkerboard (`efude_canvas::CHECKER_GREY`).
const CHECKER_GREY: f32 = 214.0;
const HAS_MASK: u32 = 16u;

fn to_linear(c: f32) -> f32 {
    if (c <= 0.04045) { return c / 12.92; }
    return pow((c + 0.055) / 1.055, 2.4);
}
fn to_srgb(c: f32) -> f32 {
    let v = clamp(c, 0.0, 1.0);
    if (v <= 0.0031308) { return v * 12.92; }
    return 1.055 * pow(v, 1.0 / 2.4) - 0.055;
}
fn blend(mode: u32, s: f32, d: f32) -> f32 {
    if (mode == 1u) { return s * d; }
    if (mode == 2u) { return 1.0 - (1.0 - s) * (1.0 - d); }
    if (mode == 3u) {
        if (d < 0.5) { return 2.0 * s * d; }
        return 1.0 - 2.0 * (1.0 - s) * (1.0 - d);
    }
    if (mode == 4u) { return min(s, d); }
    if (mode == 5u) { return max(s, d); }
    if (mode == 6u) {
        if (d <= 0.0) { return 0.0; }
        if (s >= 1.0) { return 1.0; }
        return min(1.0, d / (1.0 - s));
    }
    if (mode == 7u) {
        if (d >= 1.0) { return 1.0; }
        if (s <= 0.0) { return 0.0; }
        return 1.0 - min(1.0, (1.0 - d) / s);
    }
    if (mode == 8u) {
        if (s < 0.5) { return 2.0 * s * d; }
        return 1.0 - 2.0 * (1.0 - s) * (1.0 - d);
    }
    if (mode == 9u) {
        if (s <= 0.5) { return d - (1.0 - 2.0 * s) * d * (1.0 - d); }
        var g = sqrt(max(d, 0.0));
        if (d <= 0.25) { g = ((16.0 * d - 12.0) * d + 4.0) * d; }
        return d + (2.0 * s - 1.0) * (g - d);
    }
    if (mode == 10u) { return abs(d - s); }
    if (mode == 11u) { return s + d - 2.0 * s * d; }
    if (mode == 12u) { return min(s + d, 1.0); }
    if (mode == 13u) { return max(d - s, 0.0); }
    return s;
}
/// One colour channel of a layer over what is below, rounded to 8 bits.
fn mix_channel(mode: u32, source: f32, destination: f32, alpha: f32, linear: bool) -> f32 {
    var s = source;
    var d = destination;
    if (linear) {
        s = to_linear(s);
        d = to_linear(d);
    }
    let mixed = blend(mode, s, d);
    let result = mixed * alpha + d * (1.0 - alpha);
    let encoded = select(result, to_srgb(result), linear);
    return floor(encoded * 255.0 + 0.5) / 255.0;
}

@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let dims = textureDimensions(output_texture);
    if (id.x >= params.extent.x || id.y >= params.extent.y) { return; }
    let output_coord = params.origin + id.xy;
    if (output_coord.x >= dims.x || output_coord.y >= dims.y) { return; }
    let pixel_index = id.y * 256u + id.x;
    var destination = vec3<f32>(1.0);
    if (params.checker > 0u) {
        let square = output_coord / vec2<u32>(params.checker);
        if (((square.x + square.y) & 1u) == 1u) {
            destination = vec3<f32>(CHECKER_GREY / 255.0);
        }
    }
    var base_alpha = 0.0;
    var mask_index = params.first_mask;
    for (var i = params.first_layer; i < params.first_layer + params.layer_count; i += 1u) {
        let info = layer_info[i];
        let packed = layer_pixels[i * 65536u + pixel_index];
        var source = vec3<f32>(
            f32(packed & 255u),
            f32((packed >> 8u) & 255u),
            f32((packed >> 16u) & 255u)
        ) / 255.0;
        if ((info.flags & 8u) != 0u) {
            let t = info.layer_color_packed;
            let tint = vec3<f32>(f32(t & 255u), f32((t >> 8u) & 255u), f32((t >> 16u) & 255u)) / 255.0;
            let luma = dot(source, vec3<f32>(0.2126, 0.7152, 0.0722));
            source = floor((tint + (1.0 - tint) * luma) * 255.0 + 0.5) / 255.0;
        }
        let source_alpha = f32((packed >> 24u) & 255u) / 255.0;
        var alpha = source_alpha * info.opacity;
        if ((info.flags & HAS_MASK) != 0u) {
            alpha *= layer_coverage[mask_index * 65536u + pixel_index];
            mask_index += 1u;
        }
        let clipping = (info.flags & 1u) != 0u;
        let linear = (info.flags & 2u) != 0u;
        if (clipping) { alpha *= base_alpha; }
        if (alpha <= 0.0) { continue; }
        // One call per channel: indexing a vector as an l-value in a loop
        // makes the D3D shader compiler try to unroll the layer loop.
        destination = vec3<f32>(
            mix_channel(info.blend_mode, source.x, destination.x, alpha, linear),
            mix_channel(info.blend_mode, source.y, destination.y, alpha, linear),
            mix_channel(info.blend_mode, source.z, destination.z, alpha, linear)
        );
        if (!clipping && (info.flags & 4u) == 0u) {
            base_alpha = alpha + base_alpha * (1.0 - alpha);
        }
    }
    textureStore(output_texture, vec2<i32>(output_coord), vec4<f32>(destination, 1.0));
}
"#;

#[derive(Clone)]
pub struct GpuCompositeLayer<'a> {
    /// Complete 256×256 RGBA8 tile, in the order the document displays layers.
    pub pixels: Cow<'a, [u8]>,
    /// Combined layer and ancestor coverage, or None for full coverage.
    pub coverage: Option<Vec<f32>>,
    pub opacity: f32,
    /// Blend-mode index in the `BlendMode` declaration order.
    pub blend_mode: u32,
    pub linear_blend: bool,
    pub clipping: bool,
    /// A display backdrop, such as a guide, does not supply clipping coverage.
    pub background: bool,
    pub layer_color: Option<[u8; 3]>,
}

impl GpuCompositeLayer<'_> {
    /// Four 32-bit words in the same order as WGSL LayerInfo.
    fn metadata(&self) -> [[u8; 4]; 4] {
        let flags = u32::from(self.clipping)
            | (u32::from(self.linear_blend) << 1)
            | (u32::from(self.background) << 2)
            | (u32::from(self.layer_color.is_some()) << 3)
            | if self.coverage.is_some() { HAS_MASK } else { 0 };
        let [r, g, b] = self.layer_color.unwrap_or_default();
        [
            self.opacity.to_le_bytes(),
            self.blend_mode.to_le_bytes(),
            flags.to_le_bytes(),
            [r, g, b, 0],
        ]
    }
}

pub struct GpuCompositeTileInput<'a> {
    pub layers: Cow<'a, [GpuCompositeLayer<'a>]>,
    pub width: u32,
    pub height: u32,
    pub origin: [u32; 2],
    /// Square size of the transparency checkerboard behind the picture, in
    /// document pixels (0: white).
    pub checker: u32,
}

const TILE_PIXELS: usize = 256 * 256;
const PLANE_BYTES: u64 = TILE_PIXELS as u64 * 4;
const HAS_MASK: u32 = 1 << 4;

// A bind group holds the old buffer alive, so invalidate it whenever one
// of its buffers grows. Each caller checks the device limits before reserving.
fn reserve_buffer<'a, T>(
    device: &wgpu::Device,
    slot: &'a mut Option<wgpu::Buffer>,
    bindings: &mut Option<T>,
    label: &'static str,
    size: u64,
    usage: wgpu::BufferUsages,
) -> &'a wgpu::Buffer {
    if slot.as_ref().is_some_and(|buffer| buffer.size() < size) {
        *bindings = None;
        *slot = None;
    }
    slot.get_or_insert_with(|| {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size,
            usage: usage | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    })
}

fn staging<'a>(
    queue: &'a wgpu::Queue,
    buffer: &'a wgpu::Buffer,
    size: u64,
) -> Result<wgpu::QueueWriteBufferView<'a>, String> {
    let size = wgpu::BufferSize::new(size).ok_or("empty GPU upload")?;
    queue
        .write_buffer_with(buffer, 0, size)
        .ok_or_else(|| "GPU upload failed".into())
}

fn uniform_binding(buffer: &wgpu::Buffer, size: u64) -> wgpu::BindingResource<'_> {
    wgpu::BindingResource::Buffer(wgpu::BufferBinding {
        buffer,
        offset: 0,
        size: wgpu::BufferSize::new(size),
    })
}

#[derive(Default)]
#[cfg_attr(test, derive(Clone, Debug, PartialEq))]
struct CompositeBuffers {
    pixels: Option<wgpu::Buffer>,
    coverage: Option<wgpu::Buffer>,
    metadata: Option<wgpu::Buffer>,
    params: Option<wgpu::Buffer>,
    binding: Option<(wgpu::TextureView, wgpu::BindGroup)>,
}

#[derive(Default)]
#[cfg_attr(test, derive(Clone, Debug, PartialEq))]
struct MipBuffers {
    params: Option<wgpu::Buffer>,
    bindings: Option<(wgpu::Texture, Vec<wgpu::BindGroup>)>,
}

/// GPU layer compositing for the canvas display. (Stroke painting on the
/// GPU is `GpuCover`.)
pub struct GpuDabPipeline {
    composite_layout: wgpu::BindGroupLayout,
    composite_pipeline: wgpu::ComputePipeline,
    mip_layout: wgpu::BindGroupLayout,
    mip_pipeline: wgpu::ComputePipeline,
    // Keep writes and submission together for each set of reusable buffers.
    composite: Mutex<CompositeBuffers>,
    mips: Mutex<MipBuffers>,
    device: wgpu::Device,
    queue: wgpu::Queue,
}

impl GpuDabPipeline {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Result<Self, String> {
        device.push_error_scope(wgpu::ErrorFilter::Validation);
        let composite_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("efude-composite-layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: wgpu::BufferSize::new(32),
                    },
                    count: None,
                },
            ],
        });
        let composite_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("efude-composite-shader"),
            source: wgpu::ShaderSource::Wgsl(COMPOSITE_SHADER.into()),
        });
        let composite_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("efude-composite-pipeline-layout"),
                bind_group_layouts: &[&composite_layout],
                push_constant_ranges: &[],
            });
        let composite_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("efude-composite-pipeline"),
            layout: Some(&composite_pipeline_layout),
            module: &composite_shader,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        let mip_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("efude-mip-layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: wgpu::BufferSize::new(16),
                    },
                    count: None,
                },
            ],
        });
        let mip_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("efude-mip-shader"),
            source: wgpu::ShaderSource::Wgsl(MIP_SHADER.into()),
        });
        let mip_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("efude-mip-pipeline-layout"),
            bind_group_layouts: &[&mip_layout],
            push_constant_ranges: &[],
        });
        let mip_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("efude-mip-pipeline"),
            layout: Some(&mip_pipeline_layout),
            module: &mip_shader,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        let pipeline = Self {
            composite_layout,
            composite_pipeline,
            mip_layout,
            mip_pipeline,
            composite: Mutex::default(),
            mips: Mutex::default(),
            device: device.clone(),
            queue: queue.clone(),
        };
        if let Some(error) = pollster::block_on(device.pop_error_scope()) {
            return Err(error.to_string());
        }
        Ok(pipeline)
    }

    /// Rebuilds the mip levels of `texture` (an `Rgba8Unorm` texture with
    /// storage and texture binding) under the level-0 rectangles `rects`
    /// (`[x0, y0, x1, y1)`), so the canvas stays smooth when zoomed out.
    pub fn update_mips(&self, texture: &wgpu::Texture, rects: &[[u32; 4]]) -> Result<(), String> {
        let levels = texture.mip_level_count();
        if levels < 2 || rects.is_empty() {
            return Ok(());
        }
        let limits = self.device.limits();
        let stride = limits.min_uniform_buffer_offset_alignment.max(16) as u64;
        let size = (rects.len() as u64)
            .checked_mul(u64::from(levels - 1) * stride)
            .filter(|&n| n <= limits.max_buffer_size.min(u32::MAX as u64))
            .ok_or("GPU mip parameter buffer exceeds adapter limits")?;
        let mut cache = self.mips.lock().map_err(|_| "GPU mip cache poisoned")?;
        let MipBuffers { params, bindings } = &mut *cache;
        let params = reserve_buffer(
            &self.device,
            params,
            bindings,
            "efude-mip-params",
            size,
            wgpu::BufferUsages::UNIFORM,
        );
        if bindings.as_ref().is_some_and(|(old, _)| old != texture) {
            *bindings = None;
        }
        let (_, groups) = bindings.get_or_insert_with(|| {
            let views: Vec<_> = (0..levels)
                .map(|level| {
                    texture.create_view(&wgpu::TextureViewDescriptor {
                        format: Some(wgpu::TextureFormat::Rgba8Unorm),
                        base_mip_level: level,
                        mip_level_count: Some(1),
                        ..Default::default()
                    })
                })
                .collect();
            let groups = views
                .windows(2)
                .map(|pair| {
                    self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("efude-mip-bind-group"),
                        layout: &self.mip_layout,
                        entries: &[
                            wgpu::BindGroupEntry {
                                binding: 0,
                                resource: wgpu::BindingResource::TextureView(&pair[0]),
                            },
                            wgpu::BindGroupEntry {
                                binding: 1,
                                resource: wgpu::BindingResource::TextureView(&pair[1]),
                            },
                            wgpu::BindGroupEntry {
                                binding: 2,
                                resource: uniform_binding(params, 16),
                            },
                        ],
                    })
                })
                .collect();
            (texture.clone(), groups)
        });
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("efude-mip-encoder"),
            });
        // Queue writes all run before the passes. Each dispatch needs its own
        // aligned record, including rectangles at different mip levels.
        let mut upload = staging(&self.queue, params, size)?;
        let mut offset = 0usize;
        for (index, group) in groups.iter().enumerate() {
            let level = index + 1;
            // One pass per level: the next level reads what this one wrote.
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("efude-mip-pass"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.mip_pipeline);
            for rect in rects {
                let x0 = rect[0] >> level;
                let y0 = rect[1] >> level;
                let x1 = rect[2].div_ceil(1 << level);
                let y1 = rect[3].div_ceil(1 << level);
                if x1 <= x0 || y1 <= y0 {
                    continue;
                }
                let (w, h) = (x1 - x0, y1 - y0);
                upload[offset..offset + 16]
                    .copy_from_slice([x0, y0, w, h].map(u32::to_le_bytes).as_flattened());
                pass.set_bind_group(0, group, &[offset as u32]);
                pass.dispatch_workgroups(w.div_ceil(8), h.div_ceil(8), 1);
                offset += stride as usize;
            }
        }
        drop(upload);
        self.queue.submit(Some(encoder.finish()));
        Ok(())
    }

    /// Composite one changed document tile on the GPU. Input layers are already
    /// cropped to tile storage and carry inherited mask coverage from the caller.
    pub fn composite_tile_into(
        &self,
        layers: &[GpuCompositeLayer<'_>],
        width: u32,
        height: u32,
        output_view: &wgpu::TextureView,
        origin: [u32; 2],
        checker: u32,
    ) -> Result<(), String> {
        self.composite_tiles_into(
            &[GpuCompositeTileInput {
                layers: Cow::Borrowed(layers),
                width,
                height,
                origin,
                checker,
            }],
            output_view,
        )
    }

    /// Composite changed tiles in one submission when the batch fits the device.
    pub fn composite_tiles_into(
        &self,
        tiles: &[GpuCompositeTileInput<'_>],
        output_view: &wgpu::TextureView,
    ) -> Result<(), String> {
        if tiles.is_empty() {
            return Ok(());
        }
        let mut largest_stack = 1;
        for tile in tiles {
            if !(1..=256).contains(&tile.width)
                || !(1..=256).contains(&tile.height)
                || tile.layers.len() > 200
            {
                return Err("invalid GPU composite tile dimensions or layer count".into());
            }
            largest_stack = largest_stack.max(tile.layers.len());
            if tile.layers.iter().any(|layer| {
                layer.pixels.len() != TILE_PIXELS * 4
                    || !(0.0..=1.0).contains(&layer.opacity)
                    || layer.blend_mode > 13
                    || layer.coverage.as_ref().is_some_and(|mask| {
                        mask.len() != TILE_PIXELS || mask.iter().any(|v| !(0.0..=1.0).contains(v))
                    })
            }) {
                return Err("invalid GPU composite layer data".into());
            }
        }
        let limits = self.device.limits();
        let stride = limits.min_uniform_buffer_offset_alignment.max(32) as usize;
        let storage = limits
            .max_buffer_size
            .min(limits.max_storage_buffer_binding_size as u64);
        let max_records = limits.max_buffer_size.min(u64::from(u32::MAX)) as usize / stride;
        let max_tiles = ((storage / PLANE_BYTES) as usize / largest_stack).min(max_records);
        if max_tiles == 0 {
            return Err("GPU composite layer stack exceeds adapter limits".into());
        }
        let mut cache = self
            .composite
            .lock()
            .map_err(|_| "GPU composite cache poisoned")?;
        for batch in tiles.chunks(max_tiles) {
            self.composite_batch(batch, output_view, stride, &mut cache)?;
        }
        Ok(())
    }

    fn composite_batch(
        &self,
        tiles: &[GpuCompositeTileInput<'_>],
        output_view: &wgpu::TextureView,
        stride: usize,
        cache: &mut CompositeBuffers,
    ) -> Result<(), String> {
        let CompositeBuffers {
            pixels,
            coverage,
            metadata,
            params,
            binding,
        } = cache;
        let param_bytes = (tiles.len() * stride) as u64;
        let params = reserve_buffer(
            &self.device,
            params,
            binding,
            "efude-composite-params",
            param_bytes,
            wgpu::BufferUsages::UNIFORM,
        );
        let mut layer_count = 0u32;
        let mut mask_count = 0u32;
        {
            let mut upload = staging(&self.queue, params, param_bytes)?;
            for (record, tile) in upload.chunks_exact_mut(stride).zip(tiles) {
                // CompositeParams is still 32 bytes. Explicit ranges keep stale
                // layers out of shorter batches and permit truly empty tiles.
                let words = [
                    tile.origin[0],
                    tile.origin[1],
                    tile.width,
                    tile.height,
                    tile.checker,
                    layer_count,
                    tile.layers.len() as u32,
                    mask_count,
                ];
                record[..32].copy_from_slice(words.map(u32::to_le_bytes).as_flattened());
                layer_count += tile.layers.len() as u32;
                mask_count += tile
                    .layers
                    .iter()
                    .filter(|layer| layer.coverage.is_some())
                    .count() as u32;
            }
        }

        // Runtime-sized storage arrays need one element bound even when unused.
        // Masks occupy a dense prefix in layer order, independent of pixel slots.
        let pixel_bytes = u64::from(layer_count) * PLANE_BYTES;
        let mask_bytes = u64::from(mask_count) * PLANE_BYTES;
        let info_bytes = u64::from(layer_count) * 16;
        let pixels = reserve_buffer(
            &self.device,
            pixels,
            binding,
            "efude-composite-layer-pixels",
            pixel_bytes.max(4),
            wgpu::BufferUsages::STORAGE,
        );
        let coverage = reserve_buffer(
            &self.device,
            coverage,
            binding,
            "efude-composite-layer-coverage",
            mask_bytes.max(4),
            wgpu::BufferUsages::STORAGE,
        );
        let metadata = reserve_buffer(
            &self.device,
            metadata,
            binding,
            "efude-composite-layer-metadata",
            info_bytes.max(16),
            wgpu::BufferUsages::STORAGE,
        );
        let layers = || tiles.iter().flat_map(|tile| tile.layers.iter());
        if layer_count != 0 {
            let mut data = staging(&self.queue, pixels, pixel_bytes)?;
            let mut info = staging(&self.queue, metadata, info_bytes)?;
            for ((dst, record), layer) in data
                .chunks_exact_mut(TILE_PIXELS * 4)
                .zip(info.chunks_exact_mut(16))
                .zip(layers())
            {
                dst.copy_from_slice(&layer.pixels);
                record.copy_from_slice(layer.metadata().as_flattened());
            }
        }
        if mask_count != 0 {
            let mut data = staging(&self.queue, coverage, mask_bytes)?;
            let masks = layers().filter_map(|layer| layer.coverage.as_deref());
            for (plane, mask) in data.chunks_exact_mut(TILE_PIXELS * 4).zip(masks) {
                // Write little-endian words straight into staging, with no
                // intermediate byte vector.
                for (dst, value) in plane.as_chunks_mut::<4>().0.iter_mut().zip(mask) {
                    *dst = value.to_le_bytes();
                }
            }
        }

        if binding
            .as_ref()
            .is_some_and(|(view, _)| view != output_view)
        {
            *binding = None;
        }
        let (_, group) = binding.get_or_insert_with(|| {
            let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("efude-composite-bind-group"),
                layout: &self.composite_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: pixels.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: coverage.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: metadata.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(output_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: uniform_binding(params, 32),
                    },
                ],
            });
            (output_view.clone(), group)
        });
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("efude-composite-encoder"),
            });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("efude-composite-pass"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.composite_pipeline);
            for (i, tile) in tiles.iter().enumerate() {
                pass.set_bind_group(0, &*group, &[(i * stride) as u32]);
                pass.dispatch_workgroups(tile.width.div_ceil(8), tile.height.div_ceil(8), 1);
            }
        }
        self.queue.submit(Some(encoder.finish()));
        Ok(())
    }
}

pub const PRESENT_MODE_PREFERENCE: &str = "Mailbox";

#[cfg(test)]
mod mip_tests {
    use super::*;

    use std::sync::{MutexGuard, OnceLock};

    // Reuse one adapter and serialize validation scopes and readback, as in
    // the UI's display parity tests. Each test creates its own pipeline/cache.
    fn device() -> Option<MutexGuard<'static, (wgpu::Device, wgpu::Queue)>> {
        static GPU: OnceLock<Option<Mutex<(wgpu::Device, wgpu::Queue)>>> = OnceLock::new();
        let gpu = GPU.get_or_init(|| {
            let instance = wgpu::Instance::default();
            let Some(adapter) = pollster::block_on(
                instance.request_adapter(&wgpu::RequestAdapterOptions::default()),
            ) else {
                eprintln!("no GPU adapter; skipping composite comparison");
                return None;
            };
            eprintln!(
                "Composite adapter: {} ({:?})",
                adapter.get_info().name,
                adapter.get_info().backend
            );
            let pair = pollster::block_on(adapter.request_device(
                &wgpu::DeviceDescriptor {
                    required_limits:
                        wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
                    ..Default::default()
                },
                None,
            ))
            .unwrap();
            Some(Mutex::new(pair))
        });
        Some(
            gpu.as_ref()?
                .lock()
                .unwrap_or_else(|error| error.into_inner()),
        )
    }

    fn texture(device: &wgpu::Device, width: u32, height: u32, levels: u32) -> wgpu::Texture {
        device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: levels,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::STORAGE_BINDING
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        })
    }

    fn read_pixels(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        texture: &wgpu::Texture,
        level: u32,
    ) -> Vec<u8> {
        let width = (texture.width() >> level).max(1);
        let height = (texture.height() >> level).max(1);
        let stride = (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(stride) * u64::from(height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: level,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(stride),
                    rows_per_image: None,
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        queue.submit(Some(encoder.finish()));
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, |result| result.unwrap());
        device.poll(wgpu::Maintain::Wait);
        let data = buffer.slice(..).get_mapped_range();
        data.chunks_exact(stride as usize)
            .flat_map(|row| &row[..(width * 4) as usize])
            .copied()
            .collect()
    }

    fn solid(rgba: [u8; 4], mask: Option<f32>) -> GpuCompositeLayer<'static> {
        GpuCompositeLayer {
            pixels: rgba.repeat(TILE_PIXELS).into(),
            coverage: mask.map(|v| vec![v; TILE_PIXELS]),
            opacity: 1.0,
            blend_mode: 0,
            linear_blend: false,
            clipping: false,
            background: false,
            layer_color: None,
        }
    }

    #[test]
    fn compact_masks_and_empty_tiles_use_only_their_own_layers() {
        let Some(gpu) = device() else {
            return;
        };
        let (device, queue) = &*gpu;
        let pipeline = GpuDabPipeline::new(device, queue).unwrap();
        let snapshot = || pipeline.composite.lock().unwrap().clone();
        let target = texture(device, 4, 1, 1);
        let view = target.create_view(&Default::default());
        let red = [255, 0, 0, 255];
        let blue = [0, 0, 255, 255];
        let green = [0, 255, 0, 255];
        let plain = [solid(red, None)];
        pipeline
            .composite_tile_into(&plain, 4, 1, &view, [0, 0], 0)
            .unwrap();
        let small = snapshot();
        assert_eq!(small.coverage.as_ref().unwrap().size(), 4);
        assert_eq!(read_pixels(device, queue, &target, 0), red.repeat(4));

        let tile = |x, layers: Vec<GpuCompositeLayer<'static>>| GpuCompositeTileInput {
            layers: layers.into(),
            width: 1,
            height: 1,
            origin: [x, 0],
            checker: 1,
        };
        // The zero-coverage layer must consume its mask before the shader
        // skips it. Unmasked layers and empty tiles must consume none.
        let tiles = [
            tile(
                0,
                vec![
                    solid(blue, None),
                    solid(red, Some(0.0)),
                    solid(green, Some(0.5)),
                ],
            ),
            tile(1, vec![solid(red, Some(1.0))]),
            tile(2, vec![solid(red, None)]),
            tile(3, vec![]),
        ];
        pipeline.composite_tiles_into(&tiles, &view).unwrap();
        let large = snapshot();
        assert_ne!(small.pixels, large.pixels);
        assert_ne!(small.binding, large.binding);
        assert_eq!(large.coverage.as_ref().unwrap().size(), 3 * PLANE_BYTES);
        assert_eq!(
            read_pixels(device, queue, &target, 0),
            [[0, 128, 128, 255], red, red, [214, 214, 214, 255]].concat()
        );

        pipeline
            .composite_tile_into(&plain, 1, 1, &view, [0, 0], 0)
            .unwrap();
        pipeline
            .composite_tile_into(&[], 1, 1, &view, [1, 0], 0)
            .unwrap();
        assert_eq!(snapshot(), large);
        assert_eq!(
            read_pixels(device, queue, &target, 0),
            [red, [255; 4], red, [214, 214, 214, 255]].concat()
        );

        let other = texture(device, 1, 1, 1);
        let other_view = other.create_view(&Default::default());
        pipeline
            .composite_tile_into(&plain, 1, 1, &other_view, [0, 0], 0)
            .unwrap();
        assert_eq!(read_pixels(device, queue, &other, 0), red);
        assert_eq!(snapshot().pixels, large.pixels);
        assert_ne!(snapshot().binding, large.binding);
        let mut invalid = solid(red, Some(1.0));
        invalid.coverage.as_mut().unwrap()[0] = f32::NAN;
        assert!(
            pipeline
                .composite_tile_into(&[invalid], 1, 1, &view, [0, 0], 0)
                .is_err()
        );
    }

    #[test]
    fn mip_rectangles_keep_distinct_uniforms_and_rebind_on_resize() {
        let Some(gpu) = device() else {
            return;
        };
        let (device, queue) = &*gpu;
        let pipeline = GpuDabPipeline::new(device, queue).unwrap();
        let snapshot = || pipeline.mips.lock().unwrap().clone();
        let target = texture(device, 16, 4, 3);
        let red = [255, 0, 0, 255];
        queue.write_texture(
            target.as_image_copy(),
            &red.repeat(16 * 4),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(64),
                rows_per_image: None,
            },
            target.size(),
        );
        pipeline.update_mips(&target, &[[0, 0, 4, 4]]).unwrap();
        let small = snapshot();
        pipeline
            .update_mips(&target, &[[4, 0, 8, 4], [12, 0, 16, 4]])
            .unwrap();
        let large = snapshot();
        assert_ne!(small.params, large.params);
        assert_ne!(small.bindings, large.bindings);
        assert_eq!(
            read_pixels(device, queue, &target, 2),
            [red, red, [0; 4], red].concat()
        );
        pipeline.update_mips(&target, &[[8, 0, 12, 4]]).unwrap();
        assert_eq!(snapshot(), large);
        assert_eq!(read_pixels(device, queue, &target, 2), red.repeat(4));
        let other = texture(device, 4, 4, 2);
        pipeline.update_mips(&other, &[[0, 0, 4, 4]]).unwrap();
        assert_eq!(snapshot().params, large.params);
        assert_ne!(snapshot().bindings, large.bindings);
    }

    /// The GPU display composites exactly like the CPU compositor.
    #[test]
    fn gpu_composite_stays_within_one_byte_of_cpu() {
        compare_composites(false);
    }
    #[test]
    fn tinted_gpu_composite_stays_within_one_byte_of_cpu() {
        compare_composites(true);
    }

    fn compare_composites(tinted: bool) {
        use efude_canvas::{BlendMode, Document, Layer, composite_display};
        let Some(gpu) = device() else {
            return;
        };
        let (device, queue) = &*gpu;
        let modes = [
            BlendMode::Normal,
            BlendMode::Multiply,
            BlendMode::Screen,
            BlendMode::Overlay,
            BlendMode::SoftLight,
            BlendMode::Difference,
        ];
        let size = 64u32;
        let mut doc = Document::new(size, size);
        let mut next = 7u32;
        let mut random = move || {
            next ^= next << 13;
            next ^= next >> 17;
            next ^= next << 5;
            (next >> 8) as u8
        };
        for (i, mode) in modes.iter().enumerate() {
            let mut layer = Layer::new(i as u64 + 10, "l", size, size);
            layer.blend = *mode;
            if tinted && i % 2 == 0 {
                layer.layer_color = Some([26, 112, 231]);
            }
            layer.opacity = [1.0, 0.7, 0.45][i % 3];
            for y in 0..size {
                for x in 0..size {
                    layer
                        .pixels
                        .set_pixel(x, y, [random(), random(), random(), random()]);
                }
            }
            doc.layers.push(layer);
        }
        // Over the transparency checkerboard, which must line up too.
        let cpu = composite_display(&doc, 8);
        let layers: Vec<GpuCompositeLayer> = doc
            .layers
            .iter()
            .map(|layer| {
                let mut pixels = vec![0u8; 256 * 256 * 4];
                for y in 0..size {
                    for x in 0..size {
                        let i = ((y * 256 + x) * 4) as usize;
                        pixels[i..i + 4].copy_from_slice(&layer.pixels.pixel(x, y));
                    }
                }
                GpuCompositeLayer {
                    pixels: pixels.into(),
                    coverage: None,
                    opacity: layer.opacity,
                    blend_mode: layer.blend as u32,
                    linear_blend: false,
                    clipping: false,
                    background: false,
                    layer_color: layer.layer_color,
                }
            })
            .collect();
        let pipeline = GpuDabPipeline::new(device, queue).unwrap();
        let texture = texture(device, size, size, 1);
        let view = texture.create_view(&Default::default());
        pipeline
            .composite_tile_into(&layers, size, size, &view, [0, 0], 8)
            .unwrap();
        let gpu = read_pixels(device, queue, &texture, 0);
        let mut worst = 0;
        for y in 0..size as usize {
            for x in 0..size as usize {
                for c in 0..3 {
                    let a = cpu[(y * size as usize + x) * 4 + c] as i32;
                    let b = gpu[(y * size as usize + x) * 4 + c] as i32;
                    worst = worst.max((a - b).abs());
                }
            }
        }
        // Shader floating-point operations and UNORM storage can round at an
        // adjacent 8-bit value. Brush output itself is checked separately.
        assert!(worst <= 1, "GPU and CPU composites differ by up to {worst}");
    }

    #[test]
    fn mips_average_in_linear_light() {
        let Some(gpu) = device() else {
            return;
        };
        let (device, queue) = &*gpu;
        let pipeline = GpuDabPipeline::new(device, queue).unwrap();
        let texture = texture(device, 64, 64, 3);
        // Black and white columns.
        let mut pixels = Vec::new();
        for _ in 0..64 {
            for x in 0..64 {
                let v = if x % 2 == 0 { 0 } else { 255 };
                pixels.extend([v, v, v, 255]);
            }
        }
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(256),
                rows_per_image: None,
            },
            wgpu::Extent3d {
                width: 64,
                height: 64,
                depth_or_array_layers: 1,
            },
        );
        pipeline.update_mips(&texture, &[[0, 0, 64, 64]]).unwrap();
        let data = read_pixels(device, queue, &texture, 2);
        // Half the light: sRGB ≈ 188, the same everywhere.
        for y in 0..16 {
            for x in 0..16 {
                let v = data[(y * 16 + x) * 4];
                assert!((186..=189).contains(&v), "{x},{y}: {v}");
            }
        }
    }
}
