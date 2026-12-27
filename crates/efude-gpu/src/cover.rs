// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: 2026 Hakoniwa
//! GPU painting of opacity-capped strokes.
//!
//! `GpuCover` implements [`CoverAccelerator`]: it paints a batch of dabs the
//! same way as `efude_brush::engine::StrokeRaster::stamp` does on the CPU
//! (same coverage formulas, same f16 stroke state, same compositing), one
//! invocation per pixel. `tests` compare the two pixel by pixel.

use super::{reserve_buffer, staging};
use efude_brush::engine::{COVER_TILE, CoverAccelerator, CoverBatch, CoverTileResult};

const COVER_SHADER: &str = r#"
struct Params {
    dab_count: u32,
    tile_count: u32,
    eraser: u32,
    pencil: u32,
    grain_strength: f32,
    grain_scale: f32,
    grain_fixed: u32,
    grain_origin_x: f32,
    grain_origin_y: f32,
    tip_width: u32,
    tip_height: u32,
    tip_offset: u32,
    grain_width: u32,
    grain_height: u32,
    grain_offset: u32,
    tile_offset: u32,
    cell_offset: u32,
    grain_rotation: f32,
    alpha_lock: u32,
    _padding2: u32,
    _padding3: u32,
};

const TILE: u32 = 64u;
const DAB_FLOATS: u32 = 16u;
const TILE_WORDS: u32 = 8u;

// Two storage buffers only, so the pipeline also runs on devices with the
// downlevel limit of four storage buffers per stage.
@group(0) @binding(0) var<uniform> params: Params;
// Read-only words, at the offsets in `params`:
//   dabs (16 f32 bits each: cx cy radius thin_alpha aspect sin cos edge reach
//   alpha r g b), tile headers (origin_x origin_y width height first count
//   _ _) followed by the dab index lists, cells (packed RGBA8 base pixel,
//   selection 0..255), then tip and grain coverage (one texel per word).
@group(0) @binding(1) var<storage, read> input: array<u32>;
// Per cell, 6 words: stroke state r g b a (f32 bits), packed RGBA8 result,
// and 1 when a dab reached the pixel.
@group(0) @binding(2) var<storage, read_write> io: array<u32>;

fn dab_value(d: u32, field: u32) -> f32 {
    return bitcast<f32>(input[d + field]);
}

fn f16_round(value: f32) -> f32 {
    return unpack2x16float(pack2x16float(vec2<f32>(value, 0.0))).x;
}

fn round_half_up(value: f32) -> f32 {
    return floor(value + 0.5);
}

fn round_half_up3(value: vec3<f32>) -> vec3<f32> {
    return floor(value + vec3<f32>(0.5));
}

fn texel(offset: u32, width: u32, x: u32, y: u32) -> f32 {
    return f32(input[offset + y * width + x]) / 255.0;
}

fn tip_bilinear(u_in: f32, v_in: f32) -> f32 {
    let width = params.tip_width;
    let height = params.tip_height;
    let max_u = f32(width - 1u);
    let max_v = f32(height - 1u);
    if (u_in < -0.5 || u_in > max_u + 0.5 || v_in < -0.5 || v_in > max_v + 0.5) {
        return 0.0;
    }
    let u = clamp(u_in, 0.0, max_u);
    let v = clamp(v_in, 0.0, max_v);
    let x0 = u32(floor(u));
    let y0 = u32(floor(v));
    let x1 = min(x0 + 1u, width - 1u);
    let y1 = min(y0 + 1u, height - 1u);
    let fx = u - f32(x0);
    let fy = v - f32(y0);
    let offset = params.tip_offset;
    let top = texel(offset, width, x0, y0) * (1.0 - fx) + texel(offset, width, x1, y0) * fx;
    let bottom = texel(offset, width, x0, y1) * (1.0 - fx) + texel(offset, width, x1, y1) * fx;
    return top * (1.0 - fy) + bottom * fy;
}

fn rem_euclid(value: i32, modulus: i32) -> i32 {
    return ((value % modulus) + modulus) % modulus;
}

fn grain_noise(x: u32, y: u32, for_grain: bool, center: vec2<f32>) -> f32 {
    let scale = max(params.grain_scale, 0.05);
    var gx = f32(x);
    var gy = f32(y);
    if (params.grain_fixed == 0u) {
        gx = gx - center.x;
        gy = gy - center.y;
    } else if (params.grain_rotation != 0.0) {
        let dx = gx - params.grain_origin_x;
        let dy = gy - params.grain_origin_y;
        let c = cos(params.grain_rotation);
        let s = sin(params.grain_rotation);
        gx = params.grain_origin_x + c * dx - s * dy;
        gy = params.grain_origin_y + s * dx + c * dy;
    }
    if (params.grain_width > 0u) {
        let w = i32(params.grain_width);
        let h = i32(params.grain_height);
        let tx = rem_euclid(i32(floor(gx * scale)), w);
        let ty = rem_euclid(i32(floor(gy * scale)), h);
        return texel(params.grain_offset, params.grain_width, u32(tx), u32(ty));
    }
    var ix = i32(x);
    var iy = i32(y);
    if (for_grain) {
        ix = i32(floor(gx * scale));
        iy = i32(floor(gy * scale));
    }
    let mixed = (ix * 374761393) ^ (iy * 668265263) ^ 0x51ed270b;
    let bits = bitcast<u32>(mixed * 1274126177);
    return f32(bits) / 4294967295.0;
}

@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let tile = id.z;
    if (tile >= params.tile_count) { return; }
    let header = params.tile_offset + tile * TILE_WORDS;
    let origin_x = input[header];
    let origin_y = input[header + 1u];
    let width = input[header + 2u];
    let height = input[header + 3u];
    let first = input[header + 4u];
    let count = input[header + 5u];
    let lx = id.x;
    let ly = id.y;
    if (lx >= width || ly >= height) { return; }
    let cell = tile * TILE * TILE + ly * TILE + lx;
    let x = origin_x + lx;
    let y = origin_y + ly;
    let io_base = cell * 6u;
    var st = vec4<f32>(
        bitcast<f32>(io[io_base]),
        bitcast<f32>(io[io_base + 1u]),
        bitcast<f32>(io[io_base + 2u]),
        bitcast<f32>(io[io_base + 3u]),
    );
    var touched = 0u;
    let cell_word = params.cell_offset + cell * 2u;
    let packed = input[cell_word];
    if (params.alpha_lock != 0u && (params.eraser != 0u || (packed >> 24u) == 0u)) {
        io[io_base + 4u] = packed;
        io[io_base + 5u] = 0u;
        return;
    }
    let selection = f32(input[cell_word + 1u]) / 255.0;
    for (var k = 0u; k < count; k = k + 1u) {
        let d = input[first + k] * DAB_FLOATS;
        let cx = dab_value(d, 0u);
        let cy = dab_value(d, 1u);
        let radius = dab_value(d, 2u);
        let thin_alpha = dab_value(d, 3u);
        let aspect = dab_value(d, 4u);
        let s = dab_value(d, 5u);
        let c = dab_value(d, 6u);
        let edge = dab_value(d, 7u);
        let reach = dab_value(d, 8u);
        let alpha = dab_value(d, 9u);
        let dx = f32(x) + 0.5 - cx;
        let dy = f32(y) + 0.5 - cy;
        let local_x = dx * c + dy * s;
        let local_y = -dx * s + dy * c;
        let distance2 = local_x * local_x / (aspect * aspect) + local_y * local_y * (aspect * aspect);
        if (distance2 > reach * reach) { continue; }
        if (selection <= 0.0) { continue; }
        var coverage = clamp((radius - sqrt(distance2)) / edge + 0.5, 0.0, 1.0);
        if (coverage <= 0.0) { continue; }
        touched = 1u;
        coverage = coverage * thin_alpha;
        if (params.tip_width > 0u && params.tip_height > 0u) {
            let u = (local_x / (radius * aspect) * 0.5 + 0.5) * f32(params.tip_width - 1u);
            let v = (local_y * aspect / radius * 0.5 + 0.5) * f32(params.tip_height - 1u);
            coverage = coverage * tip_bilinear(u, v);
        }
        if (params.grain_strength > 0.0) {
            let noise = grain_noise(x, y, true, vec2<f32>(cx, cy));
            coverage = coverage * (1.0 - clamp(params.grain_strength, 0.0, 1.0) * (1.0 - noise));
        }
        var grain = 1.0;
        if (params.pencil != 0u) {
            grain = 0.38 + 0.62 * grain_noise(x, y, false, vec2<f32>(cx, cy));
        }
        let value = clamp(alpha * coverage * grain * selection, 0.0, 1.0);
        if (params.eraser != 0u) {
            if (value > st.w) {
                st.w = f16_round(value);
            }
        } else if (value >= st.w) {
            st.w = f16_round(value);
            st.x = f16_round(dab_value(d, 10u));
            st.y = f16_round(dab_value(d, 11u));
            st.z = f16_round(dab_value(d, 12u));
        }
    }
    io[io_base] = bitcast<u32>(st.x);
    io[io_base + 1u] = bitcast<u32>(st.y);
    io[io_base + 2u] = bitcast<u32>(st.z);
    io[io_base + 3u] = bitcast<u32>(st.w);
    // Exact integer channels, as on the CPU (no unorm round trip).
    let base_i = vec4<u32>(packed & 255u, (packed >> 8u) & 255u, (packed >> 16u) & 255u, (packed >> 24u) & 255u);
    let base = vec4<f32>(base_i) / 255.0;
    var out = vec4<u32>(0u);
    if (params.alpha_lock != 0u) {
        let rgb = st.xyz * 255.0 * st.w + vec3<f32>(base_i.xyz) * (1.0 - st.w);
        out = vec4<u32>(vec3<u32>(round_half_up3(rgb)), base_i.w);
    } else if (params.eraser != 0u) {
        let a = u32(clamp(round_half_up(f32(base_i.w) * (1.0 - st.w)), 0.0, 255.0));
        if (a > 0u) {
            out = vec4<u32>(base_i.xyz, a);
        }
    } else {
        let a = st.w;
        let out_alpha = a + base.w * (1.0 - a);
        if (out_alpha > 0.0) {
            let rgb = (st.xyz * a + base.xyz * base.w * (1.0 - a)) / out_alpha;
            out = vec4<u32>(vec3<u32>(clamp(round_half_up3(rgb * 255.0), vec3<f32>(0.0), vec3<f32>(255.0))), 0u);
        }
        out.w = u32(clamp(round_half_up(out_alpha * 255.0), 0.0, 255.0));
    }
    io[io_base + 4u] = out.x | (out.y << 8u) | (out.z << 16u) | (out.w << 24u);
    io[io_base + 5u] = touched;
}
"#;

/// Batches with more blocks than this are left to the CPU.
const MAX_TILES: usize = 4096;

#[derive(Default)]
#[cfg_attr(test, derive(Clone, Debug, PartialEq))]
struct CoverBuffers {
    params: Option<wgpu::Buffer>,
    input: Option<wgpu::Buffer>,
    io: Option<wgpu::Buffer>,
    readback: Option<wgpu::Buffer>,
    binding: Option<wgpu::BindGroup>,
}

pub struct GpuCover {
    device: wgpu::Device,
    queue: wgpu::Queue,
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::ComputePipeline,
    buffers: std::sync::Mutex<CoverBuffers>,
    batches: std::sync::atomic::AtomicU64,
}

fn storage_entry(binding: u32, read_only: bool) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

impl GpuCover {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Result<Self, String> {
        device.push_error_scope(wgpu::ErrorFilter::Validation);
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("efude-cover-layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(96),
                    },
                    count: None,
                },
                storage_entry(1, true),
                storage_entry(2, false),
            ],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("efude-cover-shader"),
            source: wgpu::ShaderSource::Wgsl(COVER_SHADER.into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("efude-cover-pipeline-layout"),
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("efude-cover-pipeline"),
            layout: Some(&pipeline_layout),
            module: &shader,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        if let Some(error) = pollster::block_on(device.pop_error_scope()) {
            return Err(format!("{error:?}"));
        }
        Ok(Self {
            device: device.clone(),
            queue: queue.clone(),
            layout,
            pipeline,
            buffers: std::sync::Mutex::default(),
            batches: std::sync::atomic::AtomicU64::new(0),
        })
    }

    /// Number of batches painted on the GPU so far.
    pub fn batches_painted(&self) -> u64 {
        self.batches.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Creates a device of its own (headless use and tests).
    pub fn with_new_device() -> Result<Self, String> {
        let instance = wgpu::Instance::default();
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
        }))
        .ok_or("no GPU adapter")?;
        #[cfg(test)]
        eprintln!(
            "Cover adapter: {} ({:?})",
            adapter.get_info().name,
            adapter.get_info().backend
        );
        let (device, queue) = pollster::block_on(adapter.request_device(
            &wgpu::DeviceDescriptor {
                label: Some("efude-cover-device"),
                required_features: wgpu::Features::empty(),
                required_limits:
                    wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
                memory_hints: Default::default(),
            },
            None,
        ))
        .map_err(|error| error.to_string())?;
        Self::new(&device, &queue)
    }

    fn run(&self, batch: &CoverBatch) -> Result<Vec<CoverTileResult>, String> {
        let tile_count = batch.tiles.len();
        if tile_count == 0 {
            return Ok(Vec::new());
        }
        if tile_count > MAX_TILES {
            return Err("batch too large".into());
        }
        let cells_per_tile = (COVER_TILE * COVER_TILE) as usize;
        if batch.tiles.iter().any(|tile| {
            tile.base.len() != cells_per_tile
                || tile.state.len() != cells_per_tile
                || tile.selection.len() != cells_per_tile
                || tile.width > COVER_TILE
                || tile.height > COVER_TILE
                || tile.dabs.iter().any(|&d| d as usize >= batch.dabs.len())
        }) {
            return Err("invalid cover tile".into());
        }
        // Compute word offsets before mapping staging memory. This avoids both
        // the packed u32 vectors and a second allocation to serialize each one.
        let valid_texture = |t: &efude_brush::engine::CoverTexture<'_>| {
            t.width != 0
                && t.height != 0
                && t.width
                    .checked_mul(t.height)
                    .is_some_and(|n| n as usize == t.coverage.len())
        };
        let tip = batch.tip.filter(valid_texture);
        let grain = batch.grain_texture.filter(valid_texture);
        let tile_offset = batch.dabs.len() * 16;
        let indices_offset = tile_offset + tile_count * 8;
        let cell_offset = indices_offset + batch.tiles.iter().map(|t| t.dabs.len()).sum::<usize>();
        let tip_offset = cell_offset + tile_count * cells_per_tile * 2;
        let grain_offset = tip_offset + tip.map_or(0, |t| t.coverage.len());
        let input_words = grain_offset + grain.map_or(0, |t| t.coverage.len());
        let io_words = tile_count * cells_per_tile * 6;
        let limits = self.device.limits();
        let max_words = limits
            .max_buffer_size
            .min(u64::from(limits.max_storage_buffer_binding_size))
            / 4;
        if input_words.max(io_words) as u64 > max_words {
            return Err("batch exceeds the storage buffer limit".into());
        }
        let input_size = input_words as u64 * 4;
        let io_size = io_words as u64 * 4;
        // Serialize the entire submit/map/unmap sequence for this readback slot.
        let mut cache = self
            .buffers
            .lock()
            .map_err(|_| "GPU cover cache poisoned")?;
        let CoverBuffers {
            params,
            input,
            io,
            readback,
            binding,
        } = &mut *cache;
        let params_buffer = reserve_buffer(
            &self.device,
            params,
            binding,
            "efude-cover-params",
            96,
            wgpu::BufferUsages::UNIFORM,
        );
        let input_buffer = reserve_buffer(
            &self.device,
            input,
            binding,
            "efude-cover-input",
            input_size,
            wgpu::BufferUsages::STORAGE,
        );
        let io_buffer = reserve_buffer(
            &self.device,
            io,
            binding,
            "efude-cover-io",
            io_size,
            wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        );
        let readback = reserve_buffer(
            &self.device,
            readback,
            binding,
            "efude-cover-readback",
            io_size,
            wgpu::BufferUsages::MAP_READ,
        );

        let mut params = [0u32; 24];
        params[0] = batch.dabs.len() as u32;
        params[1] = tile_count as u32;
        params[2] = batch.eraser as u32;
        params[3] = batch.pencil as u32;
        params[4] = batch.grain_strength.to_bits();
        params[5] = batch.grain_scale.to_bits();
        params[6] = batch.grain_fixed as u32;
        params[7] = batch.grain_origin[0].to_bits();
        params[8] = batch.grain_origin[1].to_bits();
        params[15] = tile_offset as u32;
        params[16] = cell_offset as u32;
        params[17] = batch.grain_rotation.to_bits();
        params[18] = u32::from(batch.alpha_lock);
        {
            let mut input_upload = staging(&self.queue, input_buffer, input_size)?;
            let mut io_upload = staging(&self.queue, io_buffer, io_size)?;
            let input = input_upload.as_chunks_mut::<4>().0;
            let io = io_upload.as_chunks_mut::<4>().0;
            for (words, dab) in input[..tile_offset].chunks_exact_mut(16).zip(&batch.dabs) {
                words.copy_from_slice(
                    &[
                        dab.center[0],
                        dab.center[1],
                        dab.radius,
                        dab.thin_alpha,
                        dab.aspect,
                        dab.sin,
                        dab.cos,
                        dab.edge,
                        dab.reach,
                        dab.alpha,
                        dab.color[0],
                        dab.color[1],
                        dab.color[2],
                        0.0,
                        0.0,
                        0.0,
                    ]
                    .map(f32::to_le_bytes),
                );
            }
            let mut first = indices_offset;
            for (index, tile) in batch.tiles.iter().enumerate() {
                let header = tile_offset + index * 8;
                input[header..header + 8].copy_from_slice(
                    &[
                        tile.origin[0],
                        tile.origin[1],
                        tile.width,
                        tile.height,
                        first as u32,
                        tile.dabs.len() as u32,
                        0,
                        0,
                    ]
                    .map(u32::to_le_bytes),
                );
                for &dab in &tile.dabs {
                    input[first] = dab.to_le_bytes();
                    first += 1;
                }
                for cell in 0..cells_per_tile {
                    let i = index * cells_per_tile + cell;
                    input[cell_offset + i * 2] = tile.base[cell];
                    input[cell_offset + i * 2 + 1] = u32::from(tile.selection[cell]).to_le_bytes();
                    io[i * 6..i * 6 + 4].copy_from_slice(&tile.state[cell].map(f32::to_le_bytes));
                    // Cells outside the partial tile aren't written by the shader.
                    io[i * 6 + 4] = [0; 4];
                    io[i * 6 + 5] = [0; 4];
                }
            }
            for (texture, offset, field) in [(tip, tip_offset, 9), (grain, grain_offset, 12)] {
                if let Some(texture) = texture {
                    params[field..field + 3].copy_from_slice(&[
                        texture.width,
                        texture.height,
                        offset as u32,
                    ]);
                    for (dst, &v) in input[offset..].iter_mut().zip(texture.coverage) {
                        *dst = u32::from(v).to_le_bytes();
                    }
                }
            }
        }
        self.queue.write_buffer(
            params_buffer,
            0,
            params.map(u32::to_le_bytes).as_flattened(),
        );
        let bind_group = binding.get_or_insert_with(|| {
            self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("efude-cover-bind-group"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: params_buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: input_buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: io_buffer.as_entire_binding(),
                    },
                ],
            })
        });
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("efude-cover"),
            });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("efude-cover-pass"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &*bind_group, &[]);
            let groups = COVER_TILE / 8;
            pass.dispatch_workgroups(groups, groups, tile_count as u32);
        }
        encoder.copy_buffer_to_buffer(io_buffer, 0, readback, 0, io_size);
        self.queue.submit(Some(encoder.finish()));
        let slice = readback.slice(..io_size);
        let (sender, receiver) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = sender.send(result);
        });
        self.device.poll(wgpu::Maintain::Wait);
        let mapped = receiver
            .recv()
            .map_err(|error| error.to_string())
            .and_then(|result| result.map_err(|error| error.to_string()));
        if let Err(error) = mapped {
            // A failed mapping may leave the requested range registered.
            // Let the next batch start with an unmapped readback buffer.
            cache.readback = None;
            return Err(error);
        }
        let mapped = slice.get_mapped_range();
        let words = mapped.as_chunks::<4>().0;
        let mut results = Vec::with_capacity(tile_count);
        for tile in 0..tile_count {
            let mut state = Vec::with_capacity(cells_per_tile);
            let mut touched = Vec::with_capacity(cells_per_tile);
            let mut out = Vec::with_capacity(cells_per_tile);
            for cell in 0..cells_per_tile {
                let base = (tile * cells_per_tile + cell) * 6;
                state.push([0, 1, 2, 3].map(|i| f32::from_le_bytes(words[base + i])));
                out.push(words[base + 4]);
                touched.push(words[base + 5] != [0; 4]);
            }
            results.push(CoverTileResult {
                state,
                touched,
                out,
            });
        }
        drop(mapped);
        readback.unmap();
        Ok(results)
    }
}

impl CoverAccelerator for GpuCover {
    fn paint_cover(&self, batch: &CoverBatch) -> Option<Vec<CoverTileResult>> {
        // Brush-relative bitmap grain changes texels at integer boundaries.
        // GPU and CPU float rounding can select different texels there, which
        // produces visible colour differences. Let the caller use its CPU
        // fallback until this path can be made pixel-identical.
        if batch.grain_strength > 0.0 && batch.grain_texture.is_some() && !batch.grain_fixed {
            return None;
        }
        let results = self.run(batch).ok()?;
        self.batches
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Some(results)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use efude_brush::engine::{DabStyle, DabTarget, Dynamics, StrokeRaster, dynamics};
    use efude_brush::{Brush, BrushKind, BrushTip};
    use efude_canvas::{Document, History};
    use efude_core::InkPoint;
    use glam::Vec2;

    fn gpu() -> Option<GpuCover> {
        match GpuCover::with_new_device() {
            Ok(gpu) => Some(gpu),
            // Only a missing adapter skips; any other error is a bug.
            Err(error) if error == "no GPU adapter" => {
                eprintln!("skipping GPU comparison: {error}");
                None
            }
            Err(error) => panic!("GPU cover pipeline failed: {error}"),
        }
    }

    #[test]
    fn growing_cover_buffers_are_reused_for_smaller_partial_tiles() {
        use efude_brush::engine::{CoverTile, CpuCover};
        let Some(gpu) = gpu() else {
            return;
        };
        let snapshot = || gpu.buffers.lock().unwrap().clone();
        let cells = (COVER_TILE * COVER_TILE) as usize;
        let tile = CoverTile {
            origin: [0, 0],
            width: COVER_TILE,
            height: COVER_TILE,
            dabs: vec![],
            base: vec![[15, 25, 40, 255]; cells],
            state: vec![[0.; 4]; cells],
            selection: vec![255; cells],
        };
        let mut batch = CoverBatch {
            alpha_lock: false,
            eraser: false,
            pencil: false,
            grain_strength: 0.0,
            grain_scale: 1.0,
            grain_fixed: false,
            grain_origin: [0.0; 2],
            grain_rotation: 0.0,
            tip: None,
            grain_texture: None,
            dabs: vec![],
            tiles: vec![tile.clone()],
        };
        let check = |batch: &CoverBatch<'_>| {
            assert_eq!(
                gpu.run(batch).unwrap(),
                CpuCover.paint_cover(batch).unwrap()
            );
        };
        check(&batch);
        let small = snapshot();
        batch.tiles.push(tile);
        check(&batch);
        let large = snapshot();
        assert_eq!(large.params, small.params);
        assert_ne!(large.input, small.input);
        assert_ne!(large.io, small.io);
        assert_ne!(large.readback, small.readback);
        assert_ne!(large.binding, small.binding);
        batch.tiles.truncate(1);
        batch.tiles[0].width = 1;
        batch.tiles[0].height = 1;
        batch.tiles[0].base[0] = [100, 80, 90, 255];
        check(&batch);
        assert_eq!(snapshot(), large);
    }

    fn background(width: u32, height: u32) -> Document {
        let mut doc = Document::new(width, height);
        for y in 0..height {
            for x in 0..width {
                if (x / 7 + y / 5) % 3 != 0 {
                    doc.layers[0].pixels.set_pixel(
                        x,
                        y,
                        [(x * 3) as u8, (y * 5) as u8, 120, (100 + x) as u8],
                    );
                }
            }
        }
        doc
    }

    fn wavy(n: usize, width: f32, height: f32, seed: f32) -> Vec<InkPoint> {
        (0..n)
            .map(|i| {
                let t = i as f32 / n as f32;
                let mut p = InkPoint::new(
                    8.0 + t * (width - 16.0),
                    height * 0.5 + (t * 9.0 + seed).sin() * height * 0.3,
                    0.2 + 0.8 * ((i * 7 % 23) as f32 / 22.0),
                    i as u64 * 3,
                );
                p.tilt = Vec2::new((t * 5.0).sin() * 0.6, 0.3);
                p.rotation = t * 2.0;
                p
            })
            .collect()
    }

    /// Paints `points` in `batch` sized chunks, on the CPU or the GPU.
    fn paint(
        doc: &mut Document,
        brush: &Brush,
        eraser: bool,
        size: f32,
        points: &[InkPoint],
        selection: Option<&[u8]>,
        accelerator: Option<&dyn CoverAccelerator>,
    ) {
        let mut history = History::default();
        history.begin();
        let mut raster = StrokeRaster::new([0.1, 0.2, 0.3], brush.mix.charge, Vec2::new(3.0, 4.0));
        let style = DabStyle {
            brush,
            kind: brush.kind,
            eraser,
            color: [30, 140, 220, 230],
            size,
        };
        for chunk in points.chunks(9) {
            let stamps: Vec<(InkPoint, Dynamics)> = chunk
                .iter()
                .map(|p| {
                    let d = dynamics(brush, p, raster.last_dab, 1.0);
                    let d = raster.prepare_dynamics(style, p, d);
                    raster.finish_dab(style, *p);
                    (*p, d)
                })
                .collect();
            let mut target = DabTarget {
                doc,
                layer: 0,
                selection,
                history: &mut history,
            };
            raster.stamp_many(&mut target, style, &stamps, accelerator, 0.0);
        }
        history.commit();
    }

    /// The per-dab CPU path against the batched CPU cover and (when there
    /// is an adapter) the GPU.
    fn compare(brush: Brush, eraser: bool, size: f32, with_selection: bool) {
        let expects_cpu_fallback =
            brush.grain > 0.0 && brush.grain_tip.is_some() && !brush.grain_fixed;
        let (width, height) = (150, 97);
        let points = wavy(70, width as f32, height as f32, size);
        let selection: Vec<u8> = (0..width * height)
            .map(|i| ((i % width) * 255 / width) as u8)
            .collect();
        let selection = with_selection.then_some(selection.as_slice());
        let mut cpu_doc = background(width, height);
        paint(&mut cpu_doc, &brush, eraser, size, &points, selection, None);
        let cpu = cpu_doc.layers[0].pixels.to_dense();
        assert!(
            cpu != background(width, height).layers[0].pixels.to_dense(),
            "nothing painted"
        );
        let gpu = gpu();
        let mut accelerators: Vec<(&str, &dyn CoverAccelerator)> =
            vec![("cpu cover", &efude_brush::engine::CpuCover)];
        if let Some(gpu) = &gpu {
            accelerators.push(("gpu", gpu));
        }
        for (name, accelerator) in accelerators {
            let mut doc = background(width, height);
            paint(
                &mut doc,
                &brush,
                eraser,
                size,
                &points,
                selection,
                Some(accelerator),
            );
            let other = doc.layers[0].pixels.to_dense();
            let mut worst = 0;
            let mut differing = 0;
            for (a, b) in cpu.iter().zip(&other) {
                let d = (*a as i32 - *b as i32).abs();
                worst = worst.max(d);
                if d > 0 {
                    differing += 1;
                }
            }
            assert!(
                worst <= 1,
                "{name} {:?} eraser={eraser}: max difference {worst}, {differing} channels differ",
                brush.kind
            );
        }
        if expects_cpu_fallback {
            assert_eq!(gpu.as_ref().unwrap().batches_painted(), 0);
        }
    }

    fn brush(index: usize) -> Brush {
        efude_brush::defaults().remove(index)
    }

    #[test]
    fn locked_cover_matches_cpu_and_preserves_every_alpha() {
        let gpu = gpu();
        let (w, h) = (64, 32);
        let points = wavy(28, 64., 32., 8.);
        for eraser in [false, true] {
            let mut original = background(w, h);
            original.layers[0].alpha_lock = true;
            for y in 0..h {
                for x in 0..w {
                    original.layers[0]
                        .pixels
                        .set_pixel(x, y, [90, 50, 20, (x % 3 * 89) as u8]);
                }
            }
            let mut reference = original.clone();
            let brush = brush(0);
            paint(&mut reference, &brush, eraser, 8., &points, None, None);
            for accel in std::iter::once(&efude_brush::engine::CpuCover as &dyn CoverAccelerator)
                .chain(gpu.as_ref().map(|g| g as &dyn CoverAccelerator))
            {
                let mut d = original.clone();
                paint(&mut d, &brush, eraser, 8., &points, None, Some(accel));
                for y in 0..h {
                    for x in 0..w {
                        let p = d.layers[0].pixels.pixel(x, y);
                        let base = original.layers[0].pixels.pixel(x, y);
                        assert_eq!(p[3], base[3]);
                        if eraser || base[3] == 0 {
                            assert_eq!(base, p);
                        }
                        assert!(
                            p.iter()
                                .zip(reference.layers[0].pixels.pixel(x, y))
                                .all(|(a, b)| a.abs_diff(b) <= 1)
                        );
                    }
                }
            }
        }
    }
    #[test]
    fn jitter_and_direction_match_sequential_replay_across_batch_boundaries() {
        let mut brush = brush(0);
        brush.tip_aspect = 2.;
        brush.follow_stroke_direction = true;
        brush.hue_jitter = 0.8;
        brush.saturation_jitter = 0.4;
        brush.brightness_jitter = 0.5;
        let points = wavy(70, 80., 64., 10.);
        let mut reference = Document::new(80, 64);
        let mut history = History::default();
        let mut raster = StrokeRaster::new([0.1, 0.2, 0.3], brush.mix.charge, Vec2::new(3., 4.));
        let style = DabStyle {
            brush: &brush,
            kind: brush.kind,
            eraser: false,
            color: [30, 140, 220, 230],
            size: 10.,
        };
        for p in &points {
            let d = dynamics(&brush, p, raster.last_dab, 1.);
            raster.stamp(
                &mut DabTarget {
                    doc: &mut reference,
                    layer: 0,
                    selection: None,
                    history: &mut history,
                },
                style,
                &d,
                *p,
            );
            raster.finish_dab(style, *p);
        }
        let cpu = efude_brush::engine::CpuCover;
        let gpu = gpu();
        for (accel, tolerance) in std::iter::once((&cpu as &dyn CoverAccelerator, 0))
            .chain(gpu.as_ref().map(|g| (g as &dyn CoverAccelerator, 1)))
        {
            let mut doc = Document::new(80, 64);
            paint(&mut doc, &brush, false, 10., &points, None, Some(accel));
            let reference = reference.layers[0].pixels.to_dense();
            let actual = doc.layers[0].pixels.to_dense();
            assert!(
                actual
                    .iter()
                    .zip(reference)
                    .all(|(a, b)| a.abs_diff(b) <= tolerance)
            );
        }
        if let Some(gpu) = gpu {
            assert!(gpu.batches_painted() > 0);
        }
    }
    #[test]
    fn pen_matches_cpu() {
        compare(brush(0), false, 14.0, false);
    }

    #[test]
    fn thin_pen_matches_cpu() {
        compare(brush(0), false, 1.2, false);
    }

    #[test]
    fn pencil_with_grain_and_selection_matches_cpu() {
        let mut pencil = brush(1);
        pencil.grain = 0.6;
        pencil.grain_scale = 0.7;
        compare(pencil, false, 11.0, true);
    }

    fn textured_tilt_brush() -> Brush {
        let mut b = brush(2);
        b.tilt_flattening = 0.6;
        b.tilt_rotation = 1.0;
        b.tip_aspect = 1.7;
        b.hardness = 0.4;
        b.tip = Some(BrushTip {
            width: 9,
            height: 7,
            coverage: (0..63).map(|i| ((i * 37) % 256) as u8).collect(),
        });
        b.grain_tip = Some(BrushTip {
            width: 5,
            height: 4,
            coverage: (0..20).map(|i| (i * 13) as u8).collect(),
        });
        b.grain = 0.5;
        b
    }

    #[test]
    fn bitmap_tip_without_grain_matches_cpu() {
        let mut b = textured_tilt_brush();
        b.grain = 0.0;
        b.grain_tip = None;
        compare(b, false, 25.0, false);
    }

    #[test]
    fn following_grain_without_bitmap_tip_falls_back_to_cpu() {
        let mut b = textured_tilt_brush();
        b.tip = None;
        compare(b, false, 25.0, false);
    }

    #[test]
    fn canvas_fixed_grain_texture_matches_cpu() {
        let mut b = textured_tilt_brush();
        b.tip = None;
        b.grain_fixed = true;
        compare(b, false, 25.0, false);
    }

    #[test]
    fn following_grain_with_bitmap_tip_and_tilt_falls_back_to_cpu() {
        let b = textured_tilt_brush();
        compare(b, false, 25.0, false);
    }

    #[test]
    fn eraser_matches_cpu() {
        let mut eraser = brush(7);
        eraser.opacity = 0.7;
        compare(eraser, true, 18.0, true);
    }

    #[test]
    fn non_mixing_watercolor_matches_cpu() {
        let mut water = brush(3);
        water.mix.blend = 0.0;
        water.mix.persistence = 0.0;
        compare(water, false, 30.0, false);
    }

    #[test]
    fn mixing_brushes_stay_on_the_cpu() {
        let water = brush(3);
        let style = DabStyle {
            brush: &water,
            kind: BrushKind::Watercolor,
            eraser: false,
            color: [0; 4],
            size: 10.0,
        };
        assert!(!efude_brush::engine::accelerator_can_paint(style));
    }
}
