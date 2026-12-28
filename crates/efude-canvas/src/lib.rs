// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: 2026 Hakoniwa
pub mod filters;
pub mod inspection;
mod ops;
mod warp;
pub use warp::{AffineTransform, WarpMap};
pub mod tone;
pub use ops::*;
pub mod vector;

pub use tone::{DotShape, ToneSettings};
pub use vector::{VectorAnchor, VectorPoint, VectorStroke};

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::ops::{Index, IndexMut, Range};
use std::sync::Arc;

pub const TILE_SIZE: u32 = 256;
pub const MAX_DOCUMENT_DIMENSION: u32 = 30_000;
pub const MAX_DOCUMENT_PIXELS: u64 = 100_000_000;
pub fn valid_document_dimensions(width: u32, height: u32) -> bool {
    width > 0
        && height > 0
        && width <= MAX_DOCUMENT_DIMENSION
        && height <= MAX_DOCUMENT_DIMENSION
        && (width as u64) * (height as u64) <= MAX_DOCUMENT_PIXELS
}
const TILE_BYTES: usize = (TILE_SIZE * TILE_SIZE * 4) as usize;
static ZERO: u8 = 0;
static ZERO_TILE: [u8; TILE_BYTES] = [0; TILE_BYTES];
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct TilePixels {
    width: u32,
    height: u32,
    tiles: HashMap<(u32, u32), Arc<Vec<u8>>>,
}
impl TilePixels {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            tiles: HashMap::new(),
        }
    }
    pub fn len(&self) -> usize {
        (self.width as usize)
            .saturating_mul(self.height as usize)
            .saturating_mul(4)
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    fn address(&self, index: usize) -> Option<((u32, u32), usize)> {
        if index >= self.len() {
            return None;
        }
        let p = index / 4;
        let x = p as u32 % self.width;
        let y = p as u32 / self.width;
        Some((
            (x / TILE_SIZE, y / TILE_SIZE),
            (((y % TILE_SIZE) * TILE_SIZE + x % TILE_SIZE) * 4) as usize + index % 4,
        ))
    }
    pub fn get(&self, index: usize) -> Option<&u8> {
        let (key, offset) = self.address(index)?;
        Some(
            self.tiles
                .get(&key)
                .and_then(|t| t.get(offset))
                .unwrap_or(&ZERO),
        )
    }
    pub fn get_or_tile_default(&self, index: usize, default: u8) -> Option<u8> {
        let (key, offset) = self.address(index)?;
        Some(
            self.tiles
                .get(&key)
                .and_then(|t| t.get(offset))
                .copied()
                .unwrap_or(default),
        )
    }
    pub fn get_mut(&mut self, index: usize) -> Option<&mut u8> {
        let (key, offset) = self.address(index)?;
        let tile = self
            .tiles
            .entry(key)
            .or_insert_with(|| Arc::new(vec![0; TILE_BYTES]));
        Some(&mut Arc::make_mut(tile)[offset])
    }
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        if x >= self.width || y >= self.height {
            return [0; 4];
        }
        let Some(tile) = self.tiles.get(&(x / TILE_SIZE, y / TILE_SIZE)) else {
            return [0; 4];
        };
        let offset = (((y % TILE_SIZE) * TILE_SIZE + x % TILE_SIZE) * 4) as usize;
        tile.get(offset..offset + 4)
            .and_then(|pixel| pixel.try_into().ok())
            .unwrap_or([0; 4])
    }
    pub fn pixel_or_tile_default(&self, x: u32, y: u32, default: [u8; 4]) -> [u8; 4] {
        if x >= self.width || y >= self.height {
            return default;
        }
        let key = (x / TILE_SIZE, y / TILE_SIZE);
        if !self.tiles.contains_key(&key) {
            return default;
        }
        self.pixel(x, y)
    }
    pub fn set_pixel(&mut self, x: u32, y: u32, px: [u8; 4]) {
        if x >= self.width || y >= self.height {
            return;
        }
        let i = ((y * self.width + x) * 4) as usize;
        self[i..i + 4].copy_from_slice(&px)
    }
    // Missing mask tiles mean fully visible, unlike transparent paint tiles.
    fn set_mask_pixel(&mut self, x: u32, y: u32, pixel: [u8; 4]) {
        if x >= self.width || y >= self.height {
            return;
        }
        if !self.has_tile(x, y) {
            self.ensure_tile_filled(x, y, [255; 4]);
        }
        self.set_pixel(x, y, pixel);
    }
    fn prune_white_tiles(&mut self) {
        self.tiles.retain(|_, tile| tile.iter().any(|&b| b != 255));
    }
    pub fn tiles(&self) -> impl Iterator<Item = ((u32, u32), &[u8])> {
        self.tiles.iter().map(|(&key, data)| (key, data.as_slice()))
    }
    pub fn tile_data(&self, tile_x: u32, tile_y: u32) -> Option<&[u8]> {
        self.tiles
            .get(&(tile_x, tile_y))
            .map(|data| data.as_slice())
    }
    /// Tiles whose storage differs from `before`, a clone taken earlier.
    /// Cheap: tiles are shared `Arc`s, so unchanged tiles compare by pointer.
    pub fn tiles_changed_since(&self, before: &TilePixels) -> Vec<(u32, u32)> {
        let mut changed: Vec<(u32, u32)> = self
            .tiles
            .iter()
            .filter(|(key, tile)| {
                before
                    .tiles
                    .get(key)
                    .is_none_or(|old| !Arc::ptr_eq(old, tile))
            })
            .map(|(key, _)| *key)
            .collect();
        changed.extend(
            before
                .tiles
                .keys()
                .filter(|key| !self.tiles.contains_key(key)),
        );
        changed
    }
    pub fn tile_keys(&self) -> Vec<(u32, u32)> {
        let mut keys = self.tiles.keys().copied().collect::<Vec<_>>();
        keys.sort_unstable();
        keys
    }
    pub fn ensure_tile_filled(&mut self, x: u32, y: u32, value: [u8; 4]) {
        let tile = self
            .tiles
            .entry((x / TILE_SIZE, y / TILE_SIZE))
            .or_insert_with(|| Arc::new(vec![0; TILE_BYTES]));
        for px in Arc::make_mut(tile).chunks_exact_mut(4) {
            px.copy_from_slice(&value);
        }
    }
    pub fn allocated_bytes(&self) -> usize {
        self.tiles.len() * TILE_BYTES
    }
    pub fn has_allocated_tiles(&self) -> bool {
        !self.tiles.is_empty()
    }
    pub fn has_tile(&self, x: u32, y: u32) -> bool {
        self.tiles.contains_key(&(x / TILE_SIZE, y / TILE_SIZE))
    }
    pub fn clear_tiles(&mut self) {
        self.tiles.clear();
    }
    /// Removes one tile (it becomes transparent).
    pub fn remove_tile(&mut self, tile_x: u32, tile_y: u32) {
        self.tiles.remove(&(tile_x, tile_y));
    }
    /// Mutable pixels of one tile (`TILE_SIZE`² RGBA, row-major), created
    /// transparent if missing and unshared if shared.
    pub fn tile_mut(&mut self, tile_x: u32, tile_y: u32) -> &mut [u8] {
        let tile = self
            .tiles
            .entry((tile_x, tile_y))
            .or_insert_with(|| Arc::new(vec![0; TILE_BYTES]));
        Arc::make_mut(tile).as_mut_slice()
    }
    /// Stores a tile that may be shared with other tiles or layers.
    pub fn insert_shared_tile(&mut self, tile_x: u32, tile_y: u32, tile: Arc<Vec<u8>>) {
        if tile.len() == (TILE_SIZE * TILE_SIZE * 4) as usize {
            self.tiles.insert((tile_x, tile_y), tile);
        }
    }
    /// Sets every pixel to `value`, with all tiles sharing one allocation
    /// (a tile is copied only when written). Used for masks that hide
    /// everything outside a shape.
    pub fn fill_shared(&mut self, value: [u8; 4]) {
        let tile: Arc<Vec<u8>> = Arc::new(value.repeat((TILE_SIZE * TILE_SIZE) as usize));
        self.tiles.clear();
        for ty in 0..self.height.div_ceil(TILE_SIZE) {
            for tx in 0..self.width.div_ceil(TILE_SIZE) {
                self.tiles.insert((tx, ty), tile.clone());
            }
        }
    }
    pub fn prune_empty_tiles(&mut self) {
        self.tiles.retain(|_, tile| tile.iter().any(|&b| b != 0));
    }
    pub fn from_dense(width: u32, height: u32, dense: &[u8]) -> Self {
        let mut pixels = Self::new(width, height);
        for ty in 0..height.div_ceil(TILE_SIZE) {
            let y = ty * TILE_SIZE;
            for tx in 0..width.div_ceil(TILE_SIZE) {
                let x = tx * TILE_SIZE;
                let row_bytes = (width - x).min(TILE_SIZE) as usize * 4;
                let mut tile = None;
                for dy in 0..(height - y).min(TILE_SIZE) {
                    let start = ((y + dy) as usize * width as usize + x as usize) * 4;
                    let Some(row) = dense.get(start..) else {
                        break;
                    };
                    // A short input supplies only its complete RGBA pixels.
                    let row = &row[..row_bytes.min(row.len()) / 4 * 4];
                    if row.chunks_exact(4).all(|p| p[3] == 0) {
                        continue;
                    }
                    let data = tile.get_or_insert_with(|| vec![0; TILE_BYTES]);
                    let offset = dy as usize * TILE_SIZE as usize * 4;
                    let dst = &mut data[offset..offset + row.len()];
                    dst.copy_from_slice(row);
                    // Import has always discarded RGB hidden under zero alpha.
                    for px in dst.chunks_exact_mut(4) {
                        if px[3] == 0 {
                            px.fill(0);
                        }
                    }
                }
                if let Some(data) = tile {
                    pixels.tiles.insert((tx, ty), Arc::new(data));
                }
            }
        }
        pixels
    }
    pub fn to_dense(&self) -> Vec<u8> {
        let mut out = vec![0; self.len()];
        for (&(tx, ty), tile) in &self.tiles {
            let (cols, rows) = tile_extent(self.width, self.height, (tx, ty));
            if cols == 0 || rows == 0 {
                continue;
            }
            let x = tx * TILE_SIZE;
            let y = ty * TILE_SIZE;
            for (dy, row) in tile.chunks(TILE_SIZE as usize * 4).take(rows).enumerate() {
                let start = ((y as usize + dy) * self.width as usize + x as usize) * 4;
                let bytes = cols.min(row.len() / 4) * 4;
                out[start..start + bytes].copy_from_slice(&row[..bytes]);
            }
        }
        out
    }
    pub fn chunks_exact(&self, size: usize) -> PixelChunks<'_> {
        PixelChunks {
            pixels: self,
            index: 0,
            size,
        }
    }
}
impl Index<usize> for TilePixels {
    type Output = u8;
    fn index(&self, index: usize) -> &u8 {
        self.get(index).expect("pixel index out of bounds")
    }
}
impl IndexMut<usize> for TilePixels {
    fn index_mut(&mut self, index: usize) -> &mut u8 {
        self.get_mut(index).expect("pixel index out of bounds")
    }
}
impl Index<Range<usize>> for TilePixels {
    type Output = [u8];
    fn index(&self, r: Range<usize>) -> &[u8] {
        assert!(r.end <= self.len() && r.start <= r.end);
        if r.is_empty() {
            return &[];
        }
        let (a, oa) = self.address(r.start).expect("pixel range");
        let (b, ob) = self.address(r.end - 1).expect("pixel range");
        assert_eq!(a, b, "pixel range crosses tile boundary");
        assert!(ob - oa + 1 == r.len(), "non-contiguous pixel range");
        self.tiles
            .get(&a)
            .map(|tile| &tile[oa..ob + 1])
            .unwrap_or(&ZERO_TILE[oa..ob + 1])
    }
}
impl IndexMut<Range<usize>> for TilePixels {
    fn index_mut(&mut self, r: Range<usize>) -> &mut [u8] {
        assert!(r.end <= self.len() && r.start <= r.end);
        if r.is_empty() {
            return &mut [];
        }
        let (a, oa) = self.address(r.start).expect("pixel range");
        let (b, ob) = self.address(r.end - 1).expect("pixel range");
        assert_eq!(a, b, "pixel range crosses tile boundary");
        assert!(ob - oa + 1 == r.len(), "non-contiguous pixel range");
        let tile = self
            .tiles
            .entry(a)
            .or_insert_with(|| Arc::new(vec![0; TILE_BYTES]));
        &mut Arc::make_mut(tile)[oa..ob + 1]
    }
}
pub struct PixelChunks<'a> {
    pixels: &'a TilePixels,
    index: usize,
    size: usize,
}
impl<'a> Iterator for PixelChunks<'a> {
    type Item = &'a [u8];
    fn next(&mut self) -> Option<Self::Item> {
        if self.size == 0 || self.index + self.size > self.pixels.len() {
            return None;
        }
        let start = self.index;
        self.index += self.size;
        Some(&self.pixels[start..start + self.size])
    }
}
pub fn sparse_tile_keys(layer: &Layer, width: u32, height: u32) -> Vec<(u32, u32)> {
    let mut keys = layer
        .pixels
        .tiles()
        .filter_map(|(key, data)| {
            let (tx, ty) = key;
            if tx * TILE_SIZE >= width || ty * TILE_SIZE >= height {
                return None;
            }
            let tw = TILE_SIZE.min(width - tx * TILE_SIZE) as usize;
            let th = TILE_SIZE.min(height - ty * TILE_SIZE) as usize;
            for y in 0..th {
                for x in 0..tw {
                    if data[(y * TILE_SIZE as usize + x) * 4 + 3] != 0 {
                        return Some(key);
                    }
                }
            }
            None
        })
        .collect::<Vec<_>>();
    keys.sort_unstable();
    keys
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum BlendMode {
    Normal,
    Multiply,
    Screen,
    Overlay,
    Darken,
    Lighten,
    ColorDodge,
    ColorBurn,
    HardLight,
    SoftLight,
    Difference,
    Exclusion,
    Add,
    Subtract,
}
fn blend_channel(mode: BlendMode, source: f32, destination: f32) -> f32 {
    let (s, d) = (source.clamp(0., 1.), destination.clamp(0., 1.));
    match mode {
        BlendMode::Normal => s,
        BlendMode::Multiply => s * d,
        BlendMode::Screen => 1. - (1. - s) * (1. - d),
        BlendMode::Overlay => {
            if d < 0.5 {
                2. * s * d
            } else {
                1. - 2. * (1. - s) * (1. - d)
            }
        }
        BlendMode::Darken => s.min(d),
        BlendMode::Lighten => s.max(d),
        BlendMode::ColorDodge => {
            if d <= 0. {
                0.
            } else if s >= 1. {
                1.
            } else {
                (d / (1. - s)).min(1.)
            }
        }
        BlendMode::ColorBurn => {
            if d >= 1. {
                1.
            } else if s <= 0. {
                0.
            } else {
                1. - ((1. - d) / s).min(1.)
            }
        }
        BlendMode::HardLight => {
            if s < 0.5 {
                2. * s * d
            } else {
                1. - 2. * (1. - s) * (1. - d)
            }
        }
        BlendMode::SoftLight => {
            if s <= 0.5 {
                d - (1. - 2. * s) * d * (1. - d)
            } else {
                let g = if d <= 0.25 {
                    ((16. * d - 12.) * d + 4.) * d
                } else {
                    d.sqrt()
                };
                d + (2. * s - 1.) * (g - d)
            }
        }
        BlendMode::Difference => (d - s).abs(),
        BlendMode::Exclusion => s + d - 2. * s * d,
        BlendMode::Add => (s + d).min(1.),
        BlendMode::Subtract => (d - s).max(0.),
    }
    .clamp(0., 1.)
}
/// Halves a block of an RGBA image for a display mip level. `src` is a
/// `width`×`height` block whose top-left pixel is at (`x0`, `y0`) of the
/// finer level (`x0`, `y0` even); the pixels it covers in the coarser
/// `target_width`×`target_height` level `target` are replaced by the mean
/// of their 2×2 source pixels, averaged in linear light.
#[allow(clippy::too_many_arguments)]
pub fn downsample_half_into(
    src: &[u8],
    width: u32,
    height: u32,
    x0: u32,
    y0: u32,
    target: &mut [u8],
    target_width: u32,
    target_height: u32,
) {
    downsample_half_strided(
        src,
        width,
        (width, height),
        (x0, y0),
        target,
        (target_width, target_height),
    );
}

/// Like [`downsample_half_into`], reading a rectangle directly out of a larger
/// RGBA image. `src` starts at the first pixel of the rectangle. `stride` is
/// the distance between source rows in pixels. Returns the changed half-open
/// bounds in the target, or `None` if no pixels were written.
pub fn downsample_half_strided(
    src: &[u8],
    stride: u32,
    (width, height): (u32, u32),
    (x0, y0): (u32, u32),
    target: &mut [u8],
    (target_width, target_height): (u32, u32),
) -> Option<[u32; 4]> {
    let (tx0, ty0) = (x0 / 2, y0 / 2);
    let tx1 = (x0 + width).div_ceil(2).min(target_width);
    let ty1 = (y0 + height).div_ceil(2).min(target_height);
    if width == 0 || height == 0 || tx0 >= tx1 || ty0 >= ty1 {
        return None;
    }
    static LINEAR: std::sync::OnceLock<[f32; 256]> = std::sync::OnceLock::new();
    let linear = LINEAR.get_or_init(|| std::array::from_fn(|i| srgb_to_linear(i as f32 / 255.0)));
    let src = src.as_chunks::<4>().0;
    let target = target.as_chunks_mut::<4>().0;
    let row = |y: u32| {
        let start = y.saturating_sub(y0).min(height - 1) as usize * stride as usize;
        &src[start..start + width as usize]
    };
    for ty in ty0..ty1 {
        let top = row(ty * 2);
        let bottom = row(ty * 2 + 1);
        for tx in tx0..tx1 {
            let left = (tx * 2).saturating_sub(x0).min(width - 1) as usize;
            let right = (tx * 2 + 1).saturating_sub(x0).min(width - 1) as usize;
            let [a, b, c, d] = [top[left], top[right], bottom[left], bottom[right]];
            let pixel = &mut target[(ty * target_width + tx) as usize];
            if a == b && a == c && a == d {
                *pixel = a;
                continue;
            }
            for k in 0..3 {
                let sum = linear[a[k] as usize]
                    + linear[b[k] as usize]
                    + linear[c[k] as usize]
                    + linear[d[k] as usize];
                pixel[k] = (linear_to_srgb(sum * 0.25) * 255.0)
                    .round()
                    .clamp(0.0, 255.0) as u8;
            }
            let alpha = a[3] as u16 + b[3] as u16 + c[3] as u16 + d[3] as u16;
            pixel[3] = ((alpha + 2) / 4) as u8;
        }
    }
    Some([tx0, ty0, tx1, ty1])
}
fn srgb_to_linear(value: f32) -> f32 {
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}
fn linear_to_srgb(value: f32) -> f32 {
    let value = value.clamp(0.0, 1.0);
    if value <= 0.0031308 {
        value * 12.92
    } else {
        1.055 * value.powf(1.0 / 2.4) - 0.055
    }
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum LayerKind {
    Raster,
    Folder,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Layer {
    pub id: u64,
    pub name: String,
    pub visible: bool,
    pub opacity: f32,
    pub locked: bool,
    #[serde(default)]
    pub alpha_lock: bool,
    #[serde(default)]
    pub layer_color: Option<[u8; 3]>,
    pub clipping: bool,
    pub sketch: bool,
    /// Used by fill/selection sampling, unrelated to the tracing `Document::guide`.
    pub reference: bool,
    pub blend: BlendMode,
    #[serde(default)]
    pub linear_blend: bool,
    pub kind: LayerKind,
    pub parent_id: Option<u64>,
    pub expanded: bool,
    pub pixels: TilePixels,
    pub mask: Option<TilePixels>,
    /// Shown as a halftone of its pixels' density (see `tone`).
    #[serde(default)]
    pub tone: Option<ToneSettings>,
    /// The strokes of a vector layer (`None` for other layers). The pixels
    /// are their drawing (see `vector`).
    #[serde(default)]
    pub vector: Option<Vec<VectorStroke>>,
}
impl Layer {
    pub fn new(id: u64, name: impl Into<String>, w: u32, h: u32) -> Self {
        Self {
            id,
            name: name.into(),
            visible: true,
            opacity: 1.,
            locked: false,
            alpha_lock: false,
            layer_color: None,
            clipping: false,
            sketch: false,
            reference: false,
            blend: BlendMode::Normal,
            linear_blend: false,
            kind: LayerKind::Raster,
            parent_id: None,
            expanded: true,
            pixels: TilePixels::new(w, h),
            mask: None,
            tone: None,
            vector: None,
        }
    }
    /// Whether this is a vector layer.
    pub fn is_vector(&self) -> bool {
        self.vector.is_some()
    }
    pub fn property_state(&self) -> LayerPropertyState {
        LayerPropertyState {
            name: self.name.clone(),
            visible: self.visible,
            opacity: self.opacity,
            locked: self.locked,
            alpha_lock: self.alpha_lock,
            layer_color: self.layer_color,
            clipping: self.clipping,
            sketch: self.sketch,
            reference: self.reference,
            blend: self.blend,
            linear_blend: self.linear_blend,
            kind: self.kind,
            parent_id: self.parent_id,
            expanded: self.expanded,
            tone: self.tone,
        }
    }
    fn restore_property_state(&mut self, state: &LayerPropertyState) {
        self.name = state.name.clone();
        self.visible = state.visible;
        self.opacity = state.opacity;
        self.locked = state.locked;
        self.alpha_lock = state.alpha_lock;
        self.layer_color = state.layer_color;
        self.clipping = state.clipping;
        self.sketch = state.sketch;
        self.reference = state.reference;
        self.blend = state.blend;
        self.linear_blend = state.linear_blend;
        self.kind = state.kind;
        self.parent_id = state.parent_id;
        self.expanded = state.expanded;
        self.tone = state.tone;
    }
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct LayerPropertyState {
    name: String,
    visible: bool,
    opacity: f32,
    locked: bool,
    #[serde(default)]
    pub alpha_lock: bool,
    #[serde(default)]
    pub layer_color: Option<[u8; 3]>,
    clipping: bool,
    sketch: bool,
    reference: bool,
    blend: BlendMode,
    #[serde(default)]
    linear_blend: bool,
    kind: LayerKind,
    parent_id: Option<u64>,
    expanded: bool,
    #[serde(default)]
    tone: Option<ToneSettings>,
}
#[derive(Clone)]
pub struct Document {
    pub width: u32,
    pub height: u32,
    pub dpi: f32,
    pub layers: Vec<Layer>,
    /// A tracing guide, kept outside the paint layer stack and all normal exports.
    pub guide: Option<GuideImage>,
    /// Document-level data of other components (for example comic page
    /// setup and panels), by key, as JSON text. Saved with the document.
    pub metadata: std::collections::BTreeMap<String, String>,
}

/// A document-local image shown beneath paint layers while editing. Its RGBA
/// pixels are shared by snapshots, so recording and asynchronous saves do not
/// copy the image on the UI thread.
#[derive(Clone, Serialize, Deserialize)]
pub struct GuideImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<Vec<u8>>,
    pub offset_x: f32,
    pub offset_y: f32,
    pub scale: f32,
    pub opacity: f32,
    pub visible: bool,
}

impl PartialEq for GuideImage {
    fn eq(&self, other: &Self) -> bool {
        self.width == other.width
            && self.height == other.height
            && Arc::ptr_eq(&self.rgba, &other.rgba)
            && self.offset_x == other.offset_x
            && self.offset_y == other.offset_y
            && self.scale == other.scale
            && self.opacity == other.opacity
            && self.visible == other.visible
    }
}

impl GuideImage {
    /// Sample the guide in document coordinates for display or opt-in video.
    pub fn sample(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        let source_x = ((x as f32 - self.offset_x) / self.scale).floor() as i64;
        let source_y = ((y as f32 - self.offset_y) / self.scale).floor() as i64;
        if source_x < 0
            || source_y < 0
            || source_x >= i64::from(self.width)
            || source_y >= i64::from(self.height)
        {
            return None;
        }
        let index = ((source_y as u32 * self.width + source_x as u32) * 4) as usize;
        self.rgba.get(index..index + 4)?.try_into().ok()
    }
    pub fn fit_to_canvas(
        width: u32,
        height: u32,
        rgba: Vec<u8>,
        canvas: &Document,
    ) -> Option<Self> {
        if width == 0 || height == 0 || rgba.len() != width as usize * height as usize * 4 {
            return None;
        }
        let scale = (canvas.width as f32 / width as f32).min(canvas.height as f32 / height as f32);
        Some(Self {
            width,
            height,
            rgba: Arc::new(rgba),
            offset_x: (canvas.width as f32 - width as f32 * scale) / 2.0,
            offset_y: (canvas.height as f32 - height as f32 * scale) / 2.0,
            scale,
            opacity: 0.5,
            visible: true,
        })
    }

    pub fn is_valid(&self) -> bool {
        self.width > 0
            && self.height > 0
            && self.width <= MAX_DOCUMENT_DIMENSION
            && self.height <= MAX_DOCUMENT_DIMENSION
            && u64::from(self.width) * u64::from(self.height) <= 16_777_216
            && self.rgba.len() == self.width as usize * self.height as usize * 4
            && self.offset_x.is_finite()
            && self.offset_y.is_finite()
            && self.scale.is_finite()
            && self.scale > 0.0
            && self.opacity.is_finite()
            && (0.0..=1.0).contains(&self.opacity)
    }
}
/// Where a dragged layer lands, next to a layer of the panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayerPlacement {
    Above,
    Below,
    Into,
}
/// The layer and everything inside it (a folder's contents, at any depth).
pub fn subtree_ids(layers: &[Layer], id: u64) -> Vec<u64> {
    let mut ids = vec![id];
    let mut cursor = 0;
    while cursor < ids.len() {
        let parent = ids[cursor];
        for child in layers
            .iter()
            .filter(|layer| layer.parent_id == Some(parent))
        {
            if !ids.contains(&child.id) {
                ids.push(child.id);
            }
        }
        cursor += 1;
    }
    ids
}
/// The stacking order (bottom first) the layer panel shows: each folder's
/// contents directly below it, siblings keeping their order. Layers whose
/// parent is missing (or part of a loop) count as top level.
pub fn layer_tree_order(layers: &[Layer]) -> Vec<u64> {
    let parents = layers
        .iter()
        .map(|layer| (layer.id, layer.parent_id))
        .collect::<HashMap<_, _>>();
    // Top level when the parent chain does not end at a top-level layer
    // (a missing parent or a loop).
    let parent_of = |layer: &Layer| -> Option<u64> {
        let mut seen = std::collections::HashSet::new();
        let mut current = layer.parent_id;
        while let Some(parent) = current {
            if parent == layer.id || !seen.insert(parent) {
                return None;
            }
            match parents.get(&parent) {
                Some(next) => current = *next,
                None => return None,
            }
        }
        layer.parent_id
    };
    let mut children = HashMap::<Option<u64>, Vec<usize>>::new();
    for (index, layer) in layers.iter().enumerate() {
        children.entry(parent_of(layer)).or_default().push(index);
    }
    let mut order = Vec::with_capacity(layers.len());
    let mut placed = std::collections::HashSet::with_capacity(layers.len());
    // Depth first, without recursion: a folder follows its contents.
    let mut stack: Vec<(usize, bool)> = children
        .get(&None)
        .map(|roots| roots.iter().rev().map(|&i| (i, false)).collect())
        .unwrap_or_default();
    while let Some((index, expanded)) = stack.pop() {
        let id = layers[index].id;
        if expanded {
            if placed.insert(id) {
                order.push(id);
            }
            continue;
        }
        stack.push((index, true));
        if let Some(inside) = children.get(&Some(id)) {
            stack.extend(inside.iter().rev().map(|&i| (i, false)));
        }
    }
    for layer in layers {
        if placed.insert(layer.id) {
            order.push(layer.id);
        }
    }
    order
}
/// Read the stack as the panel shows it, top to bottom. An already ordered
/// child can only belong to a folder still open on the current path.
/// Flat documents need no allocations. Fall back to the full ordering
/// rules for missing parents, loops and moves between folders.
fn layers_already_ordered(layers: &[Layer]) -> bool {
    let mut folders = Vec::new();
    for layer in layers.iter().rev() {
        if let Some(parent) = layer.parent_id {
            while folders.last() != Some(&parent) {
                if folders.pop().is_none() {
                    return false;
                }
            }
        } else {
            folders.clear();
        }
        if layer.kind == LayerKind::Folder {
            folders.push(layer.id);
        }
    }
    true
}

/// Puts the layers in `layer_tree_order` (for documents just opened).
pub fn tidy_layer_order(layers: &mut Vec<Layer>) -> bool {
    if layers_already_ordered(layers) {
        return false;
    }
    let order = layer_tree_order(layers);
    if layers
        .iter()
        .map(|layer| layer.id)
        .eq(order.iter().copied())
    {
        return false;
    }
    reorder_by_ids(layers, &order);
    true
}
fn reorder_by_ids(layers: &mut Vec<Layer>, ids: &[u64]) {
    let mut by_id = layers
        .drain(..)
        .map(|layer| (layer.id, layer))
        .collect::<HashMap<_, _>>();
    for id in ids {
        if let Some(layer) = by_id.remove(id) {
            layers.push(layer);
        }
    }
    layers.extend(by_id.into_values());
}
#[allow(clippy::too_many_arguments)] // Keeps color-plane and mask translation in one shared path.
fn translated_pixels(
    source: &TilePixels,
    old_width: u32,
    old_height: u32,
    new_width: u32,
    new_height: u32,
    offset_x: i32,
    offset_y: i32,
    mask: bool,
) -> TilePixels {
    let mut result = TilePixels::new(new_width, new_height);
    for ((tile_x, tile_y), data) in source.tiles() {
        for local_y in 0..TILE_SIZE {
            let source_y = tile_y * TILE_SIZE + local_y;
            if source_y >= old_height {
                break;
            }
            let target_y = source_y as i64 + offset_y as i64;
            if !(0..new_height as i64).contains(&target_y) {
                continue;
            }
            for local_x in 0..TILE_SIZE {
                let source_x = tile_x * TILE_SIZE + local_x;
                if source_x >= old_width {
                    break;
                }
                let target_x = source_x as i64 + offset_x as i64;
                if !(0..new_width as i64).contains(&target_x) {
                    continue;
                }
                let si = ((local_y * TILE_SIZE + local_x) * 4) as usize;
                let pixel = [data[si], data[si + 1], data[si + 2], data[si + 3]];
                if !mask && pixel == [0; 4] {
                    continue;
                }
                let tx = target_x as u32;
                let ty = target_y as u32;
                if mask && !result.has_tile(tx, ty) {
                    result.ensure_tile_filled(tx, ty, [255; 4]);
                }
                result.set_pixel(tx, ty, pixel);
            }
        }
    }
    if !mask {
        result.prune_empty_tiles();
    }
    result
}
impl Document {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            dpi: 300.,
            layers: vec![Layer::new(1, "レイヤー 1", width, height)],
            guide: None,
            metadata: Default::default(),
        }
    }
}

/// Tiles saved before the current action changed them: (layer id, 0 for
/// pixels or 1 for the mask, tile x, tile y) to the tile (none if empty).
type SavedTiles = HashMap<(u64, u8, u32, u32), Option<Arc<Vec<u8>>>>;

// Only the payload goes to disk. An inverse snapshot may contain different
// tiles, so charge it once on insertion, never on removal or spill retries.
struct StoredHistoryEntry {
    entry: HistoryEntry,
    size_bytes: usize,
}
impl StoredHistoryEntry {
    fn new(entry: HistoryEntry) -> Self {
        let size_bytes = History::entry_size(&entry);
        Self { entry, size_bytes }
    }
}

pub struct History {
    undo_names: Vec<String>,
    redo_names: Vec<String>,
    next_label: Option<String>,
    undo: Vec<StoredHistoryEntry>,
    redo: Vec<StoredHistoryEntry>,
    current: SavedTiles,
    changed_tiles: std::collections::HashSet<(u32, u32)>,
    full_redraw_pending: bool,
    pending: Vec<HistoryEntry>,
    active: bool,
    undo_bytes: usize,
    redo_bytes: usize,
    undo_spills: Vec<std::path::PathBuf>,
    redo_spills: Vec<std::path::PathBuf>,
    current_state: u64,
    saved_state: u64,
    undo_states: Vec<u64>,
    redo_states: Vec<u64>,
    document_id: u64,
    content_revision: u64,
    selection_revision: u64,
    selection_update: Option<(bool, Vec<u8>)>,
    // Source id, destination id, and whether to edit the destination's mask.
    layer_focus_update: Option<(u64, u64, bool)>,
    error: Option<String>,
}
static HISTORY_STATE_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
impl Default for History {
    fn default() -> Self {
        let initial_state = HISTORY_STATE_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let document_id = HISTORY_STATE_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Self {
            undo_names: vec![],
            redo_names: vec![],
            next_label: None,
            undo: Vec::new(),
            redo: Vec::new(),
            current: HashMap::new(),
            changed_tiles: std::collections::HashSet::new(),
            full_redraw_pending: false,
            pending: Vec::new(),
            active: false,
            undo_bytes: 0,
            redo_bytes: 0,
            undo_spills: Vec::new(),
            redo_spills: Vec::new(),
            current_state: initial_state,
            saved_state: initial_state,
            undo_states: Vec::new(),
            redo_states: Vec::new(),
            document_id,
            content_revision: 0,
            selection_revision: 0,
            selection_update: None,
            layer_focus_update: None,
            error: None,
        }
    }
}
const HISTORY_MEMORY_LIMIT: usize = 2 * 1024 * 1024 * 1024;
static HISTORY_FILE_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
const HISTORY_MAGIC: &[u8] = b"EFUDE-HISTORY-4\n";
#[derive(Serialize, Deserialize)]
enum HistoryEntry {
    Batch(Vec<HistoryEntry>),
    Tiles(Vec<TileSnapshot>),
    Insert {
        index: usize,
        layer: Layer,
    },
    Delete {
        index: usize,
        layer: Layer,
    },
    Move {
        from: usize,
        to: usize,
    },
    Order {
        before: Vec<u64>,
        after: Vec<u64>,
    },
    DocumentState {
        width: u32,
        height: u32,
        dpi: f32,
        layers: Vec<Layer>,
        guide: Option<GuideImage>,
    },
    Properties {
        id: u64,
        before: LayerPropertyState,
        after: LayerPropertyState,
    },
    Mask {
        id: u64,
        before: Option<TilePixels>,
        after: Option<TilePixels>,
    },
    /// The strokes of a vector layer from `start` on (`None`: not a vector
    /// layer).
    Vector {
        id: u64,
        start: usize,
        before: Option<Vec<VectorStroke>>,
        after: Option<Vec<VectorStroke>>,
    },
    Selection {
        before_active: bool,
        before: Vec<u8>,
        after_active: bool,
        after: Vec<u8>,
    },
    Metadata {
        key: String,
        before: Option<String>,
        after: Option<String>,
    },
    Guide(Option<GuideImage>),
    LayerFocus {
        previous: u64,
        previous_mask: bool,
        created: u64,
    },
}
type TileSnapshot = (u64, u8, u32, u32, Option<Arc<Vec<u8>>>);
impl HistoryEntry {
    fn label(&self) -> &'static str {
        match self {
            Self::Batch(entries) => entries.first().map_or("編集", Self::label),
            Self::Tiles(_) => "描画",
            Self::Insert { .. } | Self::LayerFocus { .. } => "レイヤーを追加",
            Self::Delete { .. } => "レイヤーを削除",
            Self::Move { .. } | Self::Order { .. } => "レイヤーを移動",
            Self::DocumentState { .. } => "キャンバスを編集",
            Self::Properties { .. } => "レイヤー属性",
            Self::Mask { .. } => "レイヤーマスク",
            Self::Vector { .. } => "ベクター編集",
            Self::Selection { .. } => "選択範囲",
            Self::Metadata { .. } => "文書設定",
            Self::Guide(_) => "下絵",
        }
    }
}

impl History {
    pub fn is_active(&self) -> bool {
        self.active
    }
    /// Replace the non-paint guide as one undoable document change.
    pub fn set_guide(&mut self, doc: &mut Document, guide: Option<GuideImage>) {
        if doc.guide == guide {
            return;
        }
        let previous = std::mem::replace(&mut doc.guide, guide);
        if self.active
            && let Some(HistoryEntry::Guide(original)) = self.pending.last()
        {
            if doc.guide == *original {
                self.pending.pop();
            }
            self.full_redraw_pending = true;
            return;
        }
        self.push_entry(HistoryEntry::Guide(previous));
    }
    pub fn begin(&mut self) {
        self.current.clear();
        self.pending.clear();
        self.active = true;
    }
    /// Records a whole storage tile of `layer` before it changes.
    pub fn record_tile(&mut self, layer: &Layer, tile_x: u32, tile_y: u32) {
        let key = (tile_x, tile_y);
        self.changed_tiles.insert(key);
        self.current
            .entry((layer.id, 0, key.0, key.1))
            .or_insert_with(|| layer.pixels.tiles.get(&key).cloned());
    }
    pub fn record_pixel(&mut self, layer: &Layer, index: usize) {
        if let Some((key, _)) = layer.pixels.address(index) {
            self.changed_tiles.insert(key);
            self.current
                .entry((layer.id, 0, key.0, key.1))
                .or_insert_with(|| layer.pixels.tiles.get(&key).cloned());
        }
    }
    /// Capture every in-bounds raster tile, including absent tiles that a
    /// full-layer operation may allocate while expanding blur or sharpen.
    pub fn record_all_layer_tiles(&mut self, layer: &Layer, width: u32, height: u32) {
        for ty in 0..height.div_ceil(TILE_SIZE) {
            for tx in 0..width.div_ceil(TILE_SIZE) {
                self.changed_tiles.insert((tx, ty));
                self.current
                    .entry((layer.id, 0, tx, ty))
                    .or_insert_with(|| layer.pixels.tiles.get(&(tx, ty)).cloned());
            }
        }
    }
    /// Capture every in-bounds layer-mask tile, including absent white tiles.
    pub fn record_all_mask_tiles(&mut self, layer: &Layer, width: u32, height: u32) {
        let Some(mask) = &layer.mask else {
            return;
        };
        for ty in 0..height.div_ceil(TILE_SIZE) {
            for tx in 0..width.div_ceil(TILE_SIZE) {
                self.changed_tiles.insert((tx, ty));
                self.current
                    .entry((layer.id, 1, tx, ty))
                    .or_insert_with(|| mask.tiles.get(&(tx, ty)).cloned());
            }
        }
    }
    pub fn record_mask(&mut self, layer: &Layer, index: usize) {
        if let Some(mask) = &layer.mask
            && let Some((key, _)) = mask.address(index)
        {
            self.changed_tiles.insert(key);
            self.current
                .entry((layer.id, 1, key.0, key.1))
                .or_insert_with(|| mask.tiles.get(&key).cloned());
        }
    }
    /// Return the original tile captured before the active history operation
    /// first modified it. `Some(None)` means the tile was originally sparse.
    pub fn recorded_tile(
        &self,
        layer_id: u64,
        plane: u8,
        tile_x: u32,
        tile_y: u32,
    ) -> Option<Option<&[u8]>> {
        self.current
            .get(&(layer_id, plane, tile_x, tile_y))
            .map(|tile| tile.as_ref().map(|bytes| bytes.as_slice()))
    }
    pub fn take_changed_tiles(&mut self) -> Vec<(u32, u32)> {
        self.changed_tiles.drain().collect()
    }
    pub fn take_full_redraw(&mut self) -> bool {
        std::mem::take(&mut self.full_redraw_pending)
    }
    /// Restore the document pixels captured by the active history transaction.
    /// This supports discarding a live stroke preview before applying its
    /// stabilized final samples exactly once.
    pub fn rollback_active(&mut self, doc: &mut Document) {
        for ((layer_id, plane, tx, ty), snapshot) in self.current.drain() {
            if let Some(layer) = doc.layers.iter_mut().find(|layer| layer.id == layer_id) {
                let target = if plane == 0 {
                    Some(&mut layer.pixels)
                } else {
                    layer.mask.as_mut()
                };
                if let Some(target) = target {
                    if let Some(tile) = snapshot {
                        target.tiles.insert((tx, ty), tile);
                    } else {
                        target.tiles.remove(&(tx, ty));
                    }
                }
            }
        }
    }
    pub fn set_next_label(&mut self, label: impl Into<String>) {
        self.next_label = Some(label.into());
    }
    pub fn commit_labeled(&mut self, label: impl Into<String>) {
        self.set_next_label(label);
        self.commit();
    }
    /// Finish a batch that may have left a newly inserted layer selected.
    /// The focus hint travels with the inserts, including when spilled to disk.
    pub fn commit_layer_creation(&mut self, previous: u64, previous_mask: bool, selected: u64) {
        if self.pending.iter().any(
            |entry| matches!(entry, HistoryEntry::Insert { layer, .. } if layer.id == selected),
        ) {
            self.pending.push(HistoryEntry::LayerFocus {
                previous,
                previous_mask,
                created: selected,
            });
        }
        self.commit();
    }
    /// Operation names, oldest first, including spilled entries.
    pub fn undo_labels(&self) -> Vec<String> {
        self.undo_names.clone()
    }
    /// Operation names in the order redo will apply them.
    pub fn redo_labels(&self) -> Vec<String> {
        self.redo_names.iter().rev().cloned().collect()
    }
    pub fn undo_len(&self) -> usize {
        self.undo_names.len()
    }
    pub fn redo_len(&self) -> usize {
        self.redo_names.len()
    }
    pub fn commit(&mut self) {
        if !self.current.is_empty() {
            self.pending.push(HistoryEntry::Tiles(
                self.current
                    .drain()
                    .map(|((id, plane, tx, ty), tile)| (id, plane, tx, ty, tile))
                    .collect(),
            ));
        }
        self.active = false;
        if !self.pending.is_empty() {
            let entries = std::mem::take(&mut self.pending);
            self.push_undo_entry(HistoryEntry::Batch(entries));
        }
        self.next_label = None;
    }
    /// Abandons an unfinished transaction without touching Undo, Redo or the
    /// document state token. Used when a multi-step macro cannot finish.
    pub fn cancel(&mut self, doc: &mut Document) {
        self.next_label = None;
        self.rollback_active(doc);
        let entries = std::mem::take(&mut self.pending);
        for entry in entries.into_iter().rev() {
            self.apply_history_entry(entry, doc, true);
        }
        self.active = false;
        self.full_redraw_pending = true;
    }
    /// Sets (or removes) a document metadata entry, undoably.
    pub fn set_metadata(&mut self, doc: &mut Document, key: &str, value: Option<String>) {
        let before = doc.metadata.get(key).cloned();
        if before == value {
            return;
        }
        match &value {
            Some(text) => doc.metadata.insert(key.to_owned(), text.clone()),
            None => doc.metadata.remove(key),
        };
        self.push_entry(HistoryEntry::Metadata {
            key: key.to_owned(),
            before,
            after: value,
        });
    }
    pub fn insert_layer(&mut self, layers: &mut Vec<Layer>, index: usize, layer: Layer) {
        let index = index.min(layers.len());
        layers.insert(index, layer.clone());
        self.push_entry(HistoryEntry::Insert { index, layer });
    }
    pub fn delete_layer(&mut self, layers: &mut Vec<Layer>, index: usize) {
        if index >= layers.len() {
            return;
        }
        let mut ids = vec![layers[index].id];
        let mut cursor = 0;
        while cursor < ids.len() {
            let parent_id = ids[cursor];
            for child in layers
                .iter()
                .filter(|layer| layer.parent_id == Some(parent_id))
            {
                if !ids.contains(&child.id) {
                    ids.push(child.id);
                }
            }
            cursor += 1;
        }
        let mut indices = layers
            .iter()
            .enumerate()
            .filter_map(|(i, layer)| ids.contains(&layer.id).then_some(i))
            .collect::<Vec<_>>();
        if indices.len() >= layers.len() {
            return;
        }
        let was_active = self.active;
        if !was_active {
            self.begin();
        }
        indices.sort_unstable_by(|a, b| b.cmp(a));
        for at in indices {
            let layer = layers.remove(at);
            self.push_entry(HistoryEntry::Delete { index: at, layer });
        }
        if !was_active {
            self.commit();
        }
    }
    pub fn move_layer(&mut self, layers: &mut Vec<Layer>, from: usize, to: usize) {
        if from >= layers.len() || to >= layers.len() || from == to {
            return;
        }
        let layer = layers.remove(from);
        layers.insert(to, layer);
        self.push_entry(HistoryEntry::Move { from, to });
    }
    pub fn move_layer_subtree(
        &mut self,
        layers: &mut Vec<Layer>,
        from: usize,
        to: usize,
    ) -> Option<usize> {
        if from >= layers.len()
            || to >= layers.len()
            || from == to
            || layers[from].parent_id != layers[to].parent_id
        {
            return None;
        }
        let root_id = layers[from].id;
        let mut subtree = vec![root_id];
        let mut cursor = 0;
        while cursor < subtree.len() {
            let id = subtree[cursor];
            for child in layers.iter().filter(|layer| layer.parent_id == Some(id)) {
                if !subtree.contains(&child.id) {
                    subtree.push(child.id);
                }
            }
            cursor += 1;
        }
        let before = layers.iter().map(|layer| layer.id).collect::<Vec<_>>();
        let block = layers
            .iter()
            .filter(|layer| subtree.contains(&layer.id))
            .map(|layer| layer.id)
            .collect::<Vec<_>>();
        let target_id = layers[to].id;
        let target_subtree = {
            let mut ids = vec![target_id];
            let mut cursor = 0;
            while cursor < ids.len() {
                let id = ids[cursor];
                for child in layers.iter().filter(|layer| layer.parent_id == Some(id)) {
                    if !ids.contains(&child.id) {
                        ids.push(child.id);
                    }
                }
                cursor += 1;
            }
            ids
        };
        let mut after = before
            .iter()
            .copied()
            .filter(|id| !subtree.contains(id))
            .collect::<Vec<_>>();
        let target_positions = after
            .iter()
            .enumerate()
            .filter_map(|(i, id)| target_subtree.contains(id).then_some(i))
            .collect::<Vec<_>>();
        if target_positions.is_empty() {
            return None;
        }
        let insert_at = if to > from {
            target_positions.into_iter().max().unwrap() + 1
        } else {
            target_positions.into_iter().min().unwrap()
        };
        after.splice(insert_at..insert_at, block.iter().copied());
        if before == after {
            return None;
        }
        let new_index = after.iter().position(|id| *id == root_id)?;
        let was_active = self.active;
        if !was_active {
            self.begin();
        }
        reorder_by_ids(layers, &after);
        self.push_entry(HistoryEntry::Order { before, after });
        if !was_active {
            self.commit();
        }
        Some(new_index)
    }
    /// Records a change of a vector layer's strokes (`None`: not a vector
    /// layer). Only the part from the first difference on is kept.
    pub fn record_vector(
        &mut self,
        id: u64,
        before: Option<&[VectorStroke]>,
        after: Option<&[VectorStroke]>,
    ) {
        if before == after {
            return;
        }
        let start = match (before, after) {
            (Some(a), Some(b)) => a.iter().zip(b).take_while(|(x, y)| x == y).count(),
            _ => 0,
        };
        self.push_entry(HistoryEntry::Vector {
            id,
            start,
            before: before.map(|s| s[start..].to_vec()),
            after: after.map(|s| s[start..].to_vec()),
        });
    }
    /// Keeps every folder's contents directly below the folder, as the
    /// layer panel shows them, so the picture stacks like the panel. The
    /// change joins the last undo step (the one that moved the layers).
    pub fn tidy_layer_tree(&mut self, layers: &mut Vec<Layer>) -> bool {
        if self.active || layers_already_ordered(layers) {
            return false;
        }
        let before = layers.iter().map(|layer| layer.id).collect::<Vec<_>>();
        let after = layer_tree_order(layers);
        if before == after {
            return false;
        }
        let last = self.pop_undo_entry();
        if last.is_none() && self.can_undo() {
            // An unreadable spill must not leave an unrecorded order change:
            // the preceding Insert/Delete still relies on its original indices.
            return false;
        }
        reorder_by_ids(layers, &after);
        let entry = HistoryEntry::Order { before, after };
        Self::collect_history_changes(
            &entry,
            &mut self.changed_tiles,
            &mut self.full_redraw_pending,
        );
        if let Some(last) = last {
            let batch = match last {
                HistoryEntry::Batch(mut entries) => {
                    entries.push(entry);
                    HistoryEntry::Batch(entries)
                }
                other => HistoryEntry::Batch(vec![other, entry]),
            };
            self.store_undo_entry(batch);
        }
        true
    }
    /// Moves a layer (with its contents) next to another in the panel:
    /// above or below it, or into it when it is a folder (on top of its
    /// contents). One undo step. Returns false if nothing changed.
    pub fn place_layer(
        &mut self,
        layers: &mut Vec<Layer>,
        id: u64,
        target: u64,
        placement: LayerPlacement,
    ) -> bool {
        let subtree = subtree_ids(layers, id);
        if subtree.contains(&target) {
            return false;
        }
        let Some(target_layer) = layers.iter().find(|layer| layer.id == target) else {
            return false;
        };
        let new_parent = match placement {
            LayerPlacement::Into => {
                if target_layer.kind != LayerKind::Folder {
                    return false;
                }
                Some(target)
            }
            _ => target_layer.parent_id,
        };
        let Some(index) = layers.iter().position(|layer| layer.id == id) else {
            return false;
        };
        let property_before = layers[index].property_state();
        let before = layers.iter().map(|layer| layer.id).collect::<Vec<_>>();
        let block = before
            .iter()
            .copied()
            .filter(|layer| subtree.contains(layer))
            .collect::<Vec<_>>();
        let mut after = before
            .iter()
            .copied()
            .filter(|layer| !subtree.contains(layer))
            .collect::<Vec<_>>();
        let target_block = subtree_ids(layers, target);
        let Some(target_at) = after.iter().position(|layer| *layer == target) else {
            return false;
        };
        let insert_at = match placement {
            // Above the folder or layer: after it in the stack (a folder
            // comes after its contents).
            LayerPlacement::Above => target_at + 1,
            // On top of the folder's contents: just before the folder.
            LayerPlacement::Into => target_at,
            // Below the target and everything in it.
            LayerPlacement::Below => after
                .iter()
                .position(|layer| target_block.contains(layer))
                .unwrap_or(target_at),
        };
        after.splice(insert_at..insert_at, block);
        layers[index].parent_id = new_parent;
        let property_after = layers[index].property_state();
        if before == after && property_before == property_after {
            return false;
        }
        let was_active = self.active;
        if !was_active {
            self.begin();
        }
        self.record_layer_properties(id, property_before, property_after);
        reorder_by_ids(layers, &after);
        let tidy = layer_tree_order(layers);
        reorder_by_ids(layers, &tidy);
        if before != tidy {
            self.push_entry(HistoryEntry::Order {
                before,
                after: tidy,
            });
        }
        if !was_active {
            self.commit();
        }
        true
    }
    pub fn record_layer_properties(
        &mut self,
        id: u64,
        before: LayerPropertyState,
        after: LayerPropertyState,
    ) {
        if before != after {
            self.push_entry(HistoryEntry::Properties { id, before, after });
        }
    }
    pub fn record_selection_change(
        &mut self,
        before_active: bool,
        before: Vec<u8>,
        after_active: bool,
        after: Vec<u8>,
    ) {
        if before_active != after_active || before != after {
            self.selection_revision = self.selection_revision.wrapping_add(1);
            self.push_entry(HistoryEntry::Selection {
                before_active,
                before,
                after_active,
                after,
            });
        }
    }
    pub fn set_layer_mask(&mut self, layers: &mut [Layer], index: usize, mask: Option<TilePixels>) {
        let Some(layer) = layers.get_mut(index) else {
            return;
        };
        if layer.mask.is_some() == mask.is_some() {
            return;
        }
        let id = layer.id;
        let after = mask.clone();
        let before = std::mem::replace(&mut layer.mask, mask);
        self.push_entry(HistoryEntry::Mask { id, before, after });
    }
    /// Replaces a layer's mask with another one (undoable).
    pub fn replace_layer_mask(
        &mut self,
        layers: &mut [Layer],
        index: usize,
        mask: Option<TilePixels>,
    ) {
        let Some(layer) = layers.get_mut(index) else {
            return;
        };
        let id = layer.id;
        let after = mask.clone();
        let before = std::mem::replace(&mut layer.mask, mask);
        self.push_entry(HistoryEntry::Mask { id, before, after });
    }
    // Count logical payload bytes, including shared tiles, without walking
    // pixel data. The estimate is independent of the spill encoding.
    fn entry_size(entry: &HistoryEntry) -> usize {
        use std::mem::size_of_val;

        fn plane(pixels: &TilePixels) -> usize {
            pixels.tiles.len().saturating_mul(
                TILE_BYTES + size_of::<((u32, u32), Arc<Vec<u8>>)>() + size_of::<Vec<u8>>(),
            )
        }
        fn strokes_size(strokes: &[VectorStroke]) -> usize {
            strokes.iter().fold(size_of_val(strokes), |size, stroke| {
                size.saturating_add(size_of_val(stroke.points.as_slice()))
                    .saturating_add(size_of_val(stroke.anchors.as_slice()))
            })
        }
        fn layer_payload(layer: &Layer) -> usize {
            layer
                .name
                .len()
                .saturating_add(plane(&layer.pixels))
                .saturating_add(layer.mask.as_ref().map_or(0, plane))
                .saturating_add(layer.vector.as_deref().map_or(0, strokes_size))
        }
        let guide_bytes = |guide: &Option<GuideImage>| guide.as_ref().map_or(0, |g| g.rgba.len());
        let payload = match entry {
            HistoryEntry::Batch(entries) => entries.iter().fold(0usize, |size, entry| {
                size.saturating_add(Self::entry_size(entry))
            }),
            HistoryEntry::Tiles(snapshots) => {
                snapshots
                    .iter()
                    .fold(size_of_val(snapshots.as_slice()), |size, snapshot| {
                        size.saturating_add(snapshot.4.as_ref().map_or(0, |tile| tile.len()))
                    })
            }
            HistoryEntry::Insert { layer, .. } | HistoryEntry::Delete { layer, .. } => {
                layer_payload(layer)
            }
            HistoryEntry::DocumentState { layers, guide, .. } => layers.iter().fold(
                size_of_val(layers.as_slice()).saturating_add(guide_bytes(guide)),
                |size, layer| size.saturating_add(layer_payload(layer)),
            ),
            HistoryEntry::Mask { before, after, .. } => before
                .as_ref()
                .map_or(0, plane)
                .saturating_add(after.as_ref().map_or(0, plane)),
            HistoryEntry::Vector { before, after, .. } => before
                .as_deref()
                .map_or(0, strokes_size)
                .saturating_add(after.as_deref().map_or(0, strokes_size)),
            HistoryEntry::Order { before, after } => {
                size_of_val(before.as_slice()).saturating_add(size_of_val(after.as_slice()))
            }
            HistoryEntry::Move { .. } | HistoryEntry::LayerFocus { .. } => 0,
            HistoryEntry::Properties { before, after, .. } => {
                before.name.len().saturating_add(after.name.len())
            }
            HistoryEntry::Selection { before, after, .. } => {
                before.len().saturating_add(after.len())
            }
            HistoryEntry::Guide(guide) => guide_bytes(guide),
            HistoryEntry::Metadata { key, before, after } => key
                .len()
                .saturating_add(before.as_ref().map_or(0, String::len))
                .saturating_add(after.as_ref().map_or(0, String::len)),
        };
        size_of::<HistoryEntry>().saturating_add(payload)
    }
    fn spill_path(stored: &StoredHistoryEntry) -> Option<std::path::PathBuf> {
        let id = HISTORY_FILE_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("efude-history-{}-{id}.bin", std::process::id()));
        let mut file = std::fs::File::create(&path).ok()?;
        use std::io::Write;
        if file.write_all(HISTORY_MAGIC).is_err()
            || postcard::to_io(&stored.entry, &mut file).is_err()
        {
            let _ = std::fs::remove_file(&path);
            return None;
        }
        if file.sync_all().is_err() {
            let _ = std::fs::remove_file(&path);
            return None;
        }
        Some(path)
    }
    fn load_spill(path: &std::path::Path) -> Result<HistoryEntry, String> {
        let bytes = std::fs::read(path)
            .map_err(|e| format!("Cannot read history {}: {e}", path.display()))?;
        let payload = bytes
            .strip_prefix(HISTORY_MAGIC)
            .ok_or_else(|| format!("Invalid history file: {}", path.display()))?;
        postcard::from_bytes(payload)
            .map_err(|e| format!("Invalid history data {}: {e}", path.display()))
    }
    fn clear_redo(&mut self) {
        self.redo_names.clear();
        self.redo.clear();
        self.redo_bytes = 0;
        for path in self.redo_spills.drain(..) {
            let _ = std::fs::remove_file(path);
        }
    }
    fn push_undo_entry(&mut self, entry: HistoryEntry) {
        self.clear_redo();
        self.undo_names.push(
            self.next_label
                .take()
                .unwrap_or_else(|| entry.label().into()),
        );
        let changes_document = Self::changes_document(&entry);
        if Self::changes_artwork(&entry) {
            self.content_revision = self.content_revision.wrapping_add(1);
        }
        self.store_undo_entry(entry);
        self.undo_states.push(self.current_state);
        if changes_document {
            self.current_state =
                HISTORY_STATE_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
    }
    fn changes_document(entry: &HistoryEntry) -> bool {
        match entry {
            HistoryEntry::Selection { .. } | HistoryEntry::LayerFocus { .. } => false,
            HistoryEntry::Batch(entries) => entries.iter().any(Self::changes_document),
            _ => true,
        }
    }
    fn changes_artwork(entry: &HistoryEntry) -> bool {
        match entry {
            HistoryEntry::Guide(_)
            | HistoryEntry::Selection { .. }
            | HistoryEntry::LayerFocus { .. }
            | HistoryEntry::Metadata { .. } => false,
            HistoryEntry::Batch(entries) => entries.iter().any(Self::changes_artwork),
            _ => true,
        }
    }
    fn store_undo_entry(&mut self, entry: HistoryEntry) {
        let entry = StoredHistoryEntry::new(entry);
        self.undo_bytes = self.undo_bytes.saturating_add(entry.size_bytes);
        self.undo.push(entry);
        while self.undo_bytes > HISTORY_MEMORY_LIMIT && !self.undo.is_empty() {
            let oldest = self.undo.remove(0);
            self.undo_bytes = self.undo_bytes.saturating_sub(oldest.size_bytes);
            if let Some(path) = Self::spill_path(&oldest) {
                self.undo_spills.push(path);
            } else {
                self.error =
                    Some("Cannot store Undo history on disk; it has been kept in memory".into());
                self.undo_bytes = self.undo_bytes.saturating_add(oldest.size_bytes);
                self.undo.insert(0, oldest);
                break;
            }
        }
    }
    fn push_redo_entry(&mut self, entry: HistoryEntry) {
        let entry = StoredHistoryEntry::new(entry);
        self.redo_bytes = self.redo_bytes.saturating_add(entry.size_bytes);
        self.redo.push(entry);
        while self.redo_bytes > HISTORY_MEMORY_LIMIT && !self.redo.is_empty() {
            let oldest = self.redo.remove(0);
            self.redo_bytes = self.redo_bytes.saturating_sub(oldest.size_bytes);
            if let Some(path) = Self::spill_path(&oldest) {
                self.redo_spills.push(path);
            } else {
                self.error =
                    Some("Cannot store Redo history on disk; it has been kept in memory".into());
                self.redo_bytes = self.redo_bytes.saturating_add(oldest.size_bytes);
                self.redo.insert(0, oldest);
                break;
            }
        }
    }
    fn push_entry(&mut self, entry: HistoryEntry) {
        Self::collect_history_changes(
            &entry,
            &mut self.changed_tiles,
            &mut self.full_redraw_pending,
        );
        if self.active {
            self.pending.push(entry);
        } else {
            self.push_undo_entry(HistoryEntry::Batch(vec![entry]));
        }
    }
    fn pop_undo_entry(&mut self) -> Option<HistoryEntry> {
        if let Some(entry) = self.undo.pop() {
            self.undo_bytes = self.undo_bytes.saturating_sub(entry.size_bytes);
            return Some(entry.entry);
        }
        let path = self.undo_spills.last()?;
        match Self::load_spill(path) {
            Ok(entry) => {
                let path = self.undo_spills.pop().unwrap();
                let _ = std::fs::remove_file(path);
                Some(entry)
            }
            Err(error) => {
                self.error = Some(error);
                None
            }
        }
    }
    fn pop_redo_entry(&mut self) -> Option<HistoryEntry> {
        if let Some(entry) = self.redo.pop() {
            self.redo_bytes = self.redo_bytes.saturating_sub(entry.size_bytes);
            return Some(entry.entry);
        }
        let path = self.redo_spills.last()?;
        match Self::load_spill(path) {
            Ok(entry) => {
                let path = self.redo_spills.pop().unwrap();
                let _ = std::fs::remove_file(path);
                Some(entry)
            }
            Err(error) => {
                self.error = Some(error);
                None
            }
        }
    }
    pub fn checkpoint(&mut self, layer: &Layer) {
        self.current.clear();
        for (&(tx, ty), tile) in &layer.pixels.tiles {
            self.current
                .insert((layer.id, 0, tx, ty), Some(tile.clone()));
        }
        self.commit();
    }
    pub fn resize_document(
        &mut self,
        doc: &mut Document,
        width: u32,
        height: u32,
        dpi: f32,
    ) -> Result<bool, &'static str> {
        if !valid_document_dimensions(width, height) {
            return Err("canvas dimensions exceed safety limits");
        }
        let dpi = dpi.clamp(10.0, 2400.0);
        if doc.width == width && doc.height == height && (doc.dpi - dpi).abs() < f32::EPSILON {
            return Ok(false);
        }
        let offset_x = (width as i64 - doc.width as i64) as i32 / 2;
        let offset_y = (height as i64 - doc.height as i64) as i32 / 2;
        self.resize_at(doc, width, height, dpi, offset_x, offset_y);
        Ok(true)
    }
    fn resize_at(
        &mut self,
        doc: &mut Document,
        width: u32,
        height: u32,
        dpi: f32,
        offset_x: i32,
        offset_y: i32,
    ) {
        let before = HistoryEntry::DocumentState {
            width: doc.width,
            height: doc.height,
            dpi: doc.dpi,
            layers: doc.layers.clone(),
            guide: doc.guide.clone(),
        };
        for layer in &mut doc.layers {
            layer.pixels = translated_pixels(
                &layer.pixels,
                doc.width,
                doc.height,
                width,
                height,
                offset_x,
                offset_y,
                false,
            );
            if let Some(mask) = &layer.mask {
                layer.mask = Some(translated_pixels(
                    mask, doc.width, doc.height, width, height, offset_x, offset_y, true,
                ));
            }
            if (offset_x != 0 || offset_y != 0)
                && let Some(strokes) = &mut layer.vector
            {
                // Pixels are only the vector layer's cache. Keep its editable
                // geometry aligned, without changing relative curve handles.
                for stroke in strokes {
                    for point in &mut stroke.points {
                        point.x += offset_x as f32;
                        point.y += offset_y as f32;
                    }
                    for anchor in &mut stroke.anchors {
                        anchor.x += offset_x as f32;
                        anchor.y += offset_y as f32;
                    }
                }
            }
        }
        if let Some(guide) = &mut doc.guide {
            guide.offset_x += offset_x as f32;
            guide.offset_y += offset_y as f32;
        }
        doc.width = width;
        doc.height = height;
        doc.dpi = dpi;
        self.push_entry(before);
    }
    pub fn undo(&mut self, layer: &mut Layer) {
        let mut layers = vec![layer.clone()];
        self.undo_layers(&mut layers);
        if let Some(value) = layers.pop() {
            *layer = value;
        }
    }
    pub fn undo_layers(&mut self, layers: &mut Vec<Layer>) {
        let width = layers.first().map_or(1, |layer| layer.pixels.width);
        let height = layers.first().map_or(1, |layer| layer.pixels.height);
        let mut doc = Document {
            width,
            height,
            dpi: 300.0,
            layers: std::mem::take(layers),
            guide: None,
            metadata: Default::default(),
        };
        self.undo_document(&mut doc);
        *layers = doc.layers;
    }
    pub fn undo_document(&mut self, doc: &mut Document) {
        self.selection_update = None;
        self.layer_focus_update = None;
        if let Some(entry) = self.pop_undo_entry() {
            self.redo_names
                .push(self.undo_names.pop().unwrap_or_default());
            if Self::changes_artwork(&entry) {
                self.content_revision = self.content_revision.wrapping_add(1);
            }
            let reverse = self.apply_history_entry(entry, doc, true);
            Self::collect_history_changes(
                &reverse,
                &mut self.changed_tiles,
                &mut self.full_redraw_pending,
            );
            self.push_redo_entry(reverse);
            self.redo_states.push(self.current_state);
            self.current_state = self.undo_states.pop().unwrap_or(0);
        }
    }
    pub fn redo(&mut self, layer: &mut Layer) {
        let mut layers = vec![layer.clone()];
        self.redo_layers(&mut layers);
        if let Some(value) = layers.pop() {
            *layer = value;
        }
    }
    pub fn redo_layers(&mut self, layers: &mut Vec<Layer>) {
        let width = layers.first().map_or(1, |layer| layer.pixels.width);
        let height = layers.first().map_or(1, |layer| layer.pixels.height);
        let mut doc = Document {
            width,
            height,
            dpi: 300.0,
            layers: std::mem::take(layers),
            guide: None,
            metadata: Default::default(),
        };
        self.redo_document(&mut doc);
        *layers = doc.layers;
    }
    pub fn redo_document(&mut self, doc: &mut Document) {
        self.selection_update = None;
        self.layer_focus_update = None;
        if let Some(entry) = self.pop_redo_entry() {
            self.undo_names
                .push(self.redo_names.pop().unwrap_or_default());
            if Self::changes_artwork(&entry) {
                self.content_revision = self.content_revision.wrapping_add(1);
            }
            let reverse = self.apply_history_entry(entry, doc, false);
            Self::collect_history_changes(
                &reverse,
                &mut self.changed_tiles,
                &mut self.full_redraw_pending,
            );
            self.store_undo_entry(reverse);
            self.undo_states.push(self.current_state);
            self.current_state = self.redo_states.pop().unwrap_or(self.current_state);
        }
    }
    pub fn take_selection_update(&mut self) -> Option<(bool, Vec<u8>)> {
        self.selection_update.take()
    }
    /// Restore the target layer and mask unless the user picked another
    /// surviving layer in the meantime. Pass None if the selection vanished.
    pub fn take_layer_focus(&mut self, surviving: Option<u64>) -> Option<(u64, bool)> {
        let (from, to, mask) = self.layer_focus_update.take()?;
        (surviving.is_none() || surviving == Some(from)).then_some((to, mask))
    }
    fn collect_history_changes(
        entry: &HistoryEntry,
        tiles: &mut std::collections::HashSet<(u32, u32)>,
        full_redraw: &mut bool,
    ) {
        match entry {
            HistoryEntry::Tiles(snapshots) => {
                tiles.extend(snapshots.iter().map(|snapshot| (snapshot.2, snapshot.3)));
            }
            HistoryEntry::Batch(entries) => {
                for item in entries {
                    Self::collect_history_changes(item, tiles, full_redraw);
                }
            }
            HistoryEntry::Selection { .. }
            | HistoryEntry::LayerFocus { .. }
            | HistoryEntry::Metadata { .. } => {}
            _ => *full_redraw = true,
        }
    }
    /// Returns the state token captured for an asynchronous save request.
    pub fn state_token(&self) -> u64 {
        self.current_state
    }
    pub fn document_id(&self) -> u64 {
        self.document_id
    }
    pub fn content_revision(&self) -> u64 {
        self.content_revision
    }
    /// Selection edits (including undo/redo) do not dirty the artwork.
    pub fn selection_revision(&self) -> u64 {
        self.selection_revision
    }
    /// Marks a previously captured state as saved. A later edit remains dirty.
    pub fn mark_saved(&mut self, state_token: u64) {
        self.saved_state = state_token;
    }
    /// A recovered snapshot is a new, unsaved document, even before another edit.
    pub fn mark_recovered(&mut self) {
        self.saved_state = 0;
    }
    pub fn is_dirty(&self) -> bool {
        self.current_state != self.saved_state
    }
    fn apply_history_entry(
        &mut self,
        entry: HistoryEntry,
        doc: &mut Document,
        undo: bool,
    ) -> HistoryEntry {
        match entry {
            HistoryEntry::Batch(entries) => {
                let mut result = if undo {
                    entries
                        .into_iter()
                        .rev()
                        .map(|e| self.apply_history_entry(e, doc, true))
                        .collect::<Vec<_>>()
                } else {
                    entries
                        .into_iter()
                        .map(|e| self.apply_history_entry(e, doc, false))
                        .collect::<Vec<_>>()
                };
                if undo {
                    result.reverse();
                }
                HistoryEntry::Batch(result)
            }
            HistoryEntry::DocumentState {
                width,
                height,
                dpi,
                layers,
                guide,
            } => {
                let old_width = std::mem::replace(&mut doc.width, width);
                let old_height = std::mem::replace(&mut doc.height, height);
                let old_dpi = std::mem::replace(&mut doc.dpi, dpi);
                let old_layers = std::mem::replace(&mut doc.layers, layers);
                let old_guide = std::mem::replace(&mut doc.guide, guide);
                HistoryEntry::DocumentState {
                    width: old_width,
                    height: old_height,
                    dpi: old_dpi,
                    layers: old_layers,
                    guide: old_guide,
                }
            }
            HistoryEntry::Guide(guide) => {
                HistoryEntry::Guide(std::mem::replace(&mut doc.guide, guide))
            }
            HistoryEntry::Tiles(delta) => {
                let layers = &mut doc.layers;
                let mut reverse = Vec::with_capacity(delta.len());
                for (id, plane, tx, ty, target_tile) in delta {
                    if let Some(layer) = layers.iter_mut().find(|l| l.id == id) {
                        let target = if plane == 0 {
                            Some(&mut layer.pixels)
                        } else {
                            layer.mask.as_mut()
                        };
                        if let Some(target) = target {
                            let key = (tx, ty);
                            reverse.push((id, plane, tx, ty, target.tiles.get(&key).cloned()));
                            if let Some(tile) = target_tile {
                                target.tiles.insert(key, tile);
                            } else {
                                target.tiles.remove(&key);
                            }
                        }
                    }
                }
                HistoryEntry::Tiles(reverse)
            }
            HistoryEntry::Insert { index, layer } => {
                let layers = &mut doc.layers;
                if undo {
                    if index < layers.len() {
                        let removed = layers.remove(index);
                        HistoryEntry::Insert {
                            index,
                            layer: removed,
                        }
                    } else {
                        HistoryEntry::Insert { index, layer }
                    }
                } else {
                    let at = index.min(layers.len());
                    layers.insert(at, layer.clone());
                    HistoryEntry::Insert { index: at, layer }
                }
            }
            HistoryEntry::Delete { index, layer } => {
                let layers = &mut doc.layers;
                if undo {
                    let at = index.min(layers.len());
                    layers.insert(at, layer.clone());
                    HistoryEntry::Delete { index: at, layer }
                } else if index < layers.len() {
                    let removed = layers.remove(index);
                    HistoryEntry::Delete {
                        index,
                        layer: removed,
                    }
                } else {
                    HistoryEntry::Delete { index, layer }
                }
            }
            HistoryEntry::Move { from, to } => {
                let layers = &mut doc.layers;
                let (source, destination) = if undo { (to, from) } else { (from, to) };
                if source < layers.len() {
                    let layer = layers.remove(source);
                    let at = destination.min(layers.len());
                    layers.insert(at, layer);
                    HistoryEntry::Move { from, to }
                } else {
                    HistoryEntry::Move { from, to }
                }
            }
            HistoryEntry::Order { before, after } => {
                let layers = &mut doc.layers;
                reorder_by_ids(layers, if undo { &before } else { &after });
                HistoryEntry::Order { before, after }
            }
            HistoryEntry::Vector {
                id,
                start,
                before,
                after,
            } => {
                let state = if undo { &before } else { &after };
                if let Some(layer) = doc.layers.iter_mut().find(|l| l.id == id) {
                    match state {
                        None => layer.vector = None,
                        Some(tail) => {
                            let strokes = layer.vector.get_or_insert_with(Vec::new);
                            strokes.truncate(start);
                            strokes.extend(tail.iter().cloned());
                        }
                    }
                }
                HistoryEntry::Vector {
                    id,
                    start,
                    before,
                    after,
                }
            }
            HistoryEntry::Properties { id, before, after } => {
                let layers = &mut doc.layers;
                let state = if undo { &before } else { &after };
                if let Some(layer) = layers.iter_mut().find(|l| l.id == id) {
                    layer.restore_property_state(state);
                }
                HistoryEntry::Properties { id, before, after }
            }
            HistoryEntry::Mask { id, before, after } => {
                if let Some(layer) = doc.layers.iter_mut().find(|layer| layer.id == id) {
                    layer.mask = if undo { before.clone() } else { after.clone() };
                }
                HistoryEntry::Mask { id, before, after }
            }
            HistoryEntry::LayerFocus {
                previous,
                previous_mask,
                created,
            } => {
                self.layer_focus_update = Some(if undo {
                    (created, previous, previous_mask)
                } else {
                    (previous, created, false)
                });
                entry
            }
            HistoryEntry::Metadata { key, before, after } => {
                match if undo { &before } else { &after } {
                    Some(text) => doc.metadata.insert(key.clone(), text.clone()),
                    None => doc.metadata.remove(&key),
                };
                HistoryEntry::Metadata { key, before, after }
            }
            HistoryEntry::Selection {
                before_active,
                before,
                after_active,
                after,
            } => {
                self.selection_revision = self.selection_revision.wrapping_add(1);
                self.selection_update = Some(if undo {
                    (before_active, before.clone())
                } else {
                    (after_active, after.clone())
                });
                HistoryEntry::Selection {
                    before_active,
                    before,
                    after_active,
                    after,
                }
            }
        }
    }
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty() || !self.undo_spills.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty() || !self.redo_spills.is_empty()
    }
    /// Takes the latest storage error. A failed read leaves the history
    /// entry in place so an older, incompatible difference is never applied.
    pub fn take_error(&mut self) -> Option<String> {
        self.error.take()
    }
}
impl Drop for History {
    fn drop(&mut self) {
        for path in self.undo_spills.iter().chain(self.redo_spills.iter()) {
            let _ = std::fs::remove_file(path);
        }
    }
}

pub fn composite(doc: &Document) -> Vec<u8> {
    composite_at(doc, (0, 0), 0, false)
}

/// Composite for a timelapse with the editing guide deliberately included.
pub fn composite_with_guide(doc: &Document) -> Vec<u8> {
    composite_at(doc, (0, 0), 0, true)
}

/// The light square colour of the transparency checkerboard (the other
/// squares are white).
pub const CHECKER_GREY: u8 = 214;

/// Size in document pixels of the transparency checkerboard's squares for a
/// canvas: small enough to read as a pattern, large enough not to blur into
/// grey when the whole canvas is shown.
pub fn checker_size(width: u32, height: u32) -> u32 {
    (width.min(height) / 64).clamp(8, 64)
}

/// The backdrop of the display at a document pixel: white, or the
/// checkerboard that shows transparency (`checker` is its square size; 0
/// for white).
pub fn backdrop(checker: u32, x: u32, y: u32) -> u8 {
    if checker == 0 || (x / checker + y / checker).is_multiple_of(2) {
        255
    } else {
        CHECKER_GREY
    }
}

/// `composite` for the screen: transparent parts show a checkerboard with
/// squares of `checker` pixels (0: white, as exported).
pub fn composite_display(doc: &Document, checker: u32) -> Vec<u8> {
    composite_at(doc, (0, 0), checker, true)
}

/// Tint a straight RGBA pixel using its RGB luminance and keep its alpha byte.
pub fn tint_layer_color(mut pixel: [u8; 4], tint: [u8; 3]) -> [u8; 4] {
    if pixel[3] == 0 {
        return pixel;
    }
    let [r, g, b, _] = pixel.map(|c| c as f32 / 255.0);
    let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    for (c, t) in pixel[..3].iter_mut().zip(tint) {
        let t = t as f32 / 255.;
        *c = ((t + (1. - t) * luma) * 255.).round() as u8;
    }
    pixel
}

/// Display a storage tile after halftoning and layer colour. The origin places
/// a tile from a sub-document in document coordinates.
pub fn display_tile<'a>(
    layer: &Layer,
    dpi: f32,
    tile_x: u32,
    tile_y: u32,
    origin: (u32, u32),
    tile: &'a [u8],
) -> std::borrow::Cow<'a, [u8]> {
    let mut data = tone_display_tile(layer, dpi, tile_x, tile_y, origin, tile);
    if let Some(tint) = layer.layer_color {
        for p in data.to_mut().chunks_exact_mut(4) {
            let tinted = tint_layer_color([p[0], p[1], p[2], p[3]], tint);
            p.copy_from_slice(&tinted);
        }
    }
    data
}

/// Tile after halftoning, before the GPU applies layer colour.
pub fn tone_display_tile<'a>(
    layer: &Layer,
    dpi: f32,
    tile_x: u32,
    tile_y: u32,
    origin: (u32, u32),
    tile: &'a [u8],
) -> std::borrow::Cow<'a, [u8]> {
    match &layer.tone {
        Some(settings) => std::borrow::Cow::Owned(tone::tone_tile(
            settings,
            dpi,
            (origin.0 + tile_x * TILE_SIZE, origin.1 + tile_y * TILE_SIZE),
            TILE_SIZE,
            tile,
        )),
        None => std::borrow::Cow::Borrowed(tile),
    }
}

/// A layer pixel as displayed (tone layers become halftone).
pub fn display_pixel(layer: &Layer, dpi: f32, x: u32, y: u32, pixel: [u8; 4]) -> [u8; 4] {
    let pixel = match &layer.tone {
        Some(settings) => tone::tone_pixel(settings, dpi, x, y, pixel),
        None => pixel,
    };
    layer
        .layer_color
        .map_or(pixel, |t| tint_layer_color(pixel, t))
}

fn composite_at(doc: &Document, origin: (u32, u32), checker: u32, include_guide: bool) -> Vec<u8> {
    let mut out = vec![255; (doc.width * doc.height * 4) as usize];
    if checker > 0 {
        for y in 0..doc.height {
            for x in 0..doc.width {
                let value = backdrop(checker, origin.0 + x, origin.1 + y);
                let i = ((y * doc.width + x) * 4) as usize;
                out[i..i + 3].fill(value);
            }
        }
    }
    if include_guide
        && let Some(guide) = &doc.guide
        && guide.visible
        && guide.is_valid()
    {
        for y in 0..doc.height {
            for x in 0..doc.width {
                let Some(sample) = guide.sample(origin.0 + x, origin.1 + y) else {
                    continue;
                };
                let target = ((y * doc.width + x) * 4) as usize;
                let alpha = sample[3] as f32 / 255.0 * guide.opacity;
                for channel in 0..3 {
                    out[target + channel] = (sample[channel] as f32 * alpha
                        + out[target + channel] as f32 * (1.0 - alpha))
                        .round() as u8;
                }
            }
        }
    }
    let layer_indices: HashMap<_, _> = doc
        .layers
        .iter()
        .enumerate()
        .map(|(i, layer)| (layer.id, i))
        .collect();
    let pixel_count = (doc.width * doc.height) as usize;
    let needs_base_alpha = doc.layers.iter().any(|layer| layer.clipping);
    let mut base_alpha: Option<Vec<f32>> = None;
    for layer in doc.layers.iter().filter(|l| l.kind == LayerKind::Raster) {
        let mut visible = layer.visible;
        let mut opacity = layer.opacity.clamp(0., 1.);
        let mut ancestor_masks = Vec::new();
        let mut parent = layer.parent_id;
        let mut depth = 0;
        while let Some(id) = parent {
            if depth > doc.layers.len() {
                break;
            }
            depth += 1;
            if let Some(group) = layer_indices.get(&id).map(|index| &doc.layers[*index]) {
                visible &= group.visible;
                opacity *= group.opacity.clamp(0., 1.);
                if let Some(mask) = &group.mask {
                    ancestor_masks.push(mask);
                }
                parent = group.parent_id;
            } else {
                break;
            }
        }
        if !visible {
            continue;
        }
        if needs_base_alpha
            && !layer.clipping
            && base_alpha.is_none()
            && layer.pixels.has_allocated_tiles()
        {
            base_alpha = Some(vec![0.0; pixel_count]);
        }
        for ((tile_x, tile_y), tile) in layer.pixels.tiles() {
            let origin_x = tile_x * TILE_SIZE;
            let origin_y = tile_y * TILE_SIZE;
            if origin_x >= doc.width || origin_y >= doc.height {
                continue;
            }
            let tile = display_tile(layer, doc.dpi, tile_x, tile_y, origin, tile);
            let tile_width = TILE_SIZE.min(doc.width - origin_x);
            let tile_height = TILE_SIZE.min(doc.height - origin_y);
            let ancestor_tiles = ancestor_masks
                .iter()
                .map(|mask| mask.tile_data(tile_x, tile_y))
                .collect::<Vec<_>>();
            let layer_mask_tile = layer
                .mask
                .as_ref()
                .and_then(|mask| mask.tile_data(tile_x, tile_y));
            for local_y in 0..tile_height {
                for local_x in 0..tile_width {
                    let tile_index = ((local_y * TILE_SIZE + local_x) * 4) as usize;
                    let src = &tile[tile_index..tile_index + 4];
                    let x = origin_x + local_x;
                    let y = origin_y + local_y;
                    let pixel_index = (y * doc.width + x) as usize;
                    let mut a = src[3] as f32 / 255. * opacity;
                    for mask_tile in ancestor_tiles.iter().flatten() {
                        a *= mask_tile[tile_index] as f32 / 255.;
                    }
                    if let Some(mask_tile) = layer_mask_tile {
                        a *= mask_tile[tile_index] as f32 / 255.;
                    }
                    if layer.clipping {
                        a *= base_alpha.as_ref().map_or(0., |values| values[pixel_index]);
                    }
                    if a == 0. {
                        continue;
                    }
                    let dst_index = pixel_index * 4;
                    for c in 0..3 {
                        let mut s = src[c] as f32 / 255.;
                        let mut d = out[dst_index + c] as f32 / 255.;
                        if layer.linear_blend {
                            s = srgb_to_linear(s);
                            d = srgb_to_linear(d);
                        }
                        let mixed = blend_channel(layer.blend, s, d);
                        let result = mixed * a + d * (1. - a);
                        out[dst_index + c] = ((if layer.linear_blend {
                            linear_to_srgb(result)
                        } else {
                            result
                        }) * 255.)
                            .round()
                            .clamp(0.0, 255.0) as u8;
                    }
                    if !layer.clipping
                        && let Some(values) = &mut base_alpha
                    {
                        values[pixel_index] = a + values[pixel_index] * (1. - a);
                    }
                }
            }
        }
    }
    out
}

/// Artwork on a transparent background, restricted to one storage tile.
pub fn composite_tile_transparent(doc: &Document, tx: u32, ty: u32) -> Option<(u32, u32, Vec<u8>)> {
    let (tile, origin) = tile_document(doc, tx, ty)?;
    Some((
        tile.width,
        tile.height,
        composite_transparent_at(&tile, origin, |_| true),
    ))
}

/// Recompose one sparse storage tile while preserving the original layer stack semantics.
pub fn composite_tile(doc: &Document, tile_x: u32, tile_y: u32) -> Option<(u32, u32, Vec<u8>)> {
    composite_tile_at(doc, tile_x, tile_y, 0, false)
}

/// `composite_tile` over the display backdrop (see `composite_display`).
pub fn composite_tile_display(
    doc: &Document,
    tile_x: u32,
    tile_y: u32,
    checker: u32,
) -> Option<(u32, u32, Vec<u8>)> {
    composite_tile_at(doc, tile_x, tile_y, checker, true)
}

fn composite_tile_at(
    doc: &Document,
    tile_x: u32,
    tile_y: u32,
    checker: u32,
    include_guide: bool,
) -> Option<(u32, u32, Vec<u8>)> {
    let (tile_doc, origin) = tile_document(doc, tile_x, tile_y)?;
    Some((
        tile_doc.width,
        tile_doc.height,
        composite_at(&tile_doc, origin, checker, include_guide),
    ))
}

fn tile_document(doc: &Document, tile_x: u32, tile_y: u32) -> Option<(Document, (u32, u32))> {
    let origin_x = tile_x.checked_mul(TILE_SIZE)?;
    let origin_y = tile_y.checked_mul(TILE_SIZE)?;
    if origin_x >= doc.width || origin_y >= doc.height {
        return None;
    }
    let tile_width = TILE_SIZE.min(doc.width - origin_x);
    let tile_height = TILE_SIZE.min(doc.height - origin_y);
    let mut tile_doc = Document {
        width: tile_width,
        height: tile_height,
        dpi: doc.dpi,
        layers: Vec::with_capacity(doc.layers.len()),
        guide: doc.guide.clone(),
        metadata: Default::default(),
    };
    for source_layer in &doc.layers {
        let mut layer = Layer::new(
            source_layer.id,
            source_layer.name.clone(),
            tile_width,
            tile_height,
        );
        layer.restore_property_state(&source_layer.property_state());
        let mut pixels = TilePixels::new(tile_width, tile_height);
        if let Some(source) = source_layer.pixels.tiles.get(&(tile_x, tile_y)) {
            pixels.tiles.insert((0, 0), source.clone());
        }
        layer.pixels = pixels;
        if let Some(source_mask) = &source_layer.mask {
            let mut mask = TilePixels::new(tile_width, tile_height);
            if let Some(source) = source_mask.tiles.get(&(tile_x, tile_y)) {
                mask.tiles.insert((0, 0), source.clone());
            }
            layer.mask = Some(mask);
        }
        tile_doc.layers.push(layer);
    }
    Some((tile_doc, (origin_x, origin_y)))
}

pub fn composite_transparent(doc: &Document) -> Vec<u8> {
    composite_transparent_at(doc, (0, 0), |_| true)
}

fn composite_transparent_at(
    doc: &Document,
    origin: (u32, u32),
    include: impl Fn(u64) -> bool,
) -> Vec<u8> {
    let mut out = vec![0; (doc.width * doc.height * 4) as usize];
    let layer_indices: HashMap<_, _> = doc
        .layers
        .iter()
        .enumerate()
        .map(|(i, layer)| (layer.id, i))
        .collect();
    let pixel_count = (doc.width * doc.height) as usize;
    let needs_base_alpha = doc.layers.iter().any(|layer| layer.clipping);
    let mut base_alpha: Option<Vec<f32>> = None;
    for layer in doc.layers.iter().filter(|l| l.kind == LayerKind::Raster) {
        let include_color = include(layer.id);
        let mut visible = layer.visible;
        let mut opacity = layer.opacity.clamp(0.0, 1.0);
        let mut ancestor_masks = Vec::new();
        let mut parent = layer.parent_id;
        let mut depth = 0;
        while let Some(id) = parent {
            if depth >= doc.layers.len() {
                break;
            }
            depth += 1;
            if let Some(group) = layer_indices.get(&id).map(|index| &doc.layers[*index]) {
                visible &= group.visible;
                opacity *= group.opacity.clamp(0.0, 1.0);
                if let Some(mask) = &group.mask {
                    ancestor_masks.push(mask);
                }
                parent = group.parent_id;
            } else {
                break;
            }
        }
        if !visible {
            continue;
        }
        if needs_base_alpha
            && !layer.clipping
            && base_alpha.is_none()
            && layer.pixels.has_allocated_tiles()
        {
            base_alpha = Some(vec![0.0; pixel_count]);
        }
        for ((tile_x, tile_y), tile) in layer.pixels.tiles() {
            let origin_x = tile_x * TILE_SIZE;
            let origin_y = tile_y * TILE_SIZE;
            if origin_x >= doc.width || origin_y >= doc.height {
                continue;
            }
            let tile = display_tile(layer, doc.dpi, tile_x, tile_y, origin, tile);
            let tile_width = TILE_SIZE.min(doc.width - origin_x);
            let tile_height = TILE_SIZE.min(doc.height - origin_y);
            let ancestor_tiles = ancestor_masks
                .iter()
                .map(|mask| mask.tile_data(tile_x, tile_y))
                .collect::<Vec<_>>();
            let layer_mask_tile = layer
                .mask
                .as_ref()
                .and_then(|mask| mask.tile_data(tile_x, tile_y));
            for local_y in 0..tile_height {
                for local_x in 0..tile_width {
                    let tile_index = ((local_y * TILE_SIZE + local_x) * 4) as usize;
                    let src = &tile[tile_index..tile_index + 4];
                    let x = origin_x + local_x;
                    let y = origin_y + local_y;
                    let pixel_index = (y * doc.width + x) as usize;
                    let mut sa = src[3] as f32 / 255.0 * opacity;
                    for mask_tile in ancestor_tiles.iter().flatten() {
                        sa *= mask_tile[tile_index] as f32 / 255.0;
                    }
                    if let Some(mask_tile) = layer_mask_tile {
                        sa *= mask_tile[tile_index] as f32 / 255.0;
                    }
                    if layer.clipping {
                        sa *= base_alpha.as_ref().map_or(0., |values| values[pixel_index]);
                    }
                    if sa <= 0.0 {
                        continue;
                    }
                    if !layer.clipping
                        && let Some(values) = &mut base_alpha
                    {
                        // Clipped layers affect output alpha, but must not
                        // enlarge the coverage used by later clipping runs.
                        values[pixel_index] = sa + values[pixel_index] * (1.0 - sa);
                    }
                    if !include_color {
                        continue;
                    }
                    let di = pixel_index * 4;
                    let da = out[di + 3] as f32 / 255.0;
                    let oa = sa + da * (1.0 - sa);
                    for c in 0..3 {
                        let mut s = src[c] as f32 / 255.0;
                        let mut d = out[di + c] as f32 / 255.0;
                        if layer.linear_blend {
                            s = srgb_to_linear(s);
                            d = srgb_to_linear(d);
                        }
                        let blend = blend_channel(layer.blend, s, d);
                        if oa > 0.0 {
                            let premultiplied =
                                blend * sa * da + s * sa * (1.0 - da) + d * da * (1.0 - sa);
                            let result = premultiplied / oa;
                            out[di + c] = ((if layer.linear_blend {
                                linear_to_srgb(result)
                            } else {
                                result
                            }) * 255.0)
                                .round()
                                .clamp(0.0, 255.0) as u8;
                        }
                    }
                    out[di + 3] = (oa * 255.0).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
    }
    out
}

pub fn sample_composite_pixel(doc: &Document, x: u32, y: u32) -> [u8; 4] {
    CompositeSampler::new(doc).sample(doc, x, y)
}

/// Reusable layer-ID index for many pixel samples from an unchanged layer
/// structure, such as the dabs of one wet-mixing stroke.
#[derive(Clone)]
pub struct CompositeSampler {
    layer_indices: HashMap<u64, usize>,
}
impl CompositeSampler {
    pub fn new(doc: &Document) -> Self {
        Self {
            layer_indices: doc
                .layers
                .iter()
                .enumerate()
                .map(|(index, layer)| (layer.id, index))
                .collect(),
        }
    }
    pub fn sample(&self, doc: &Document, x: u32, y: u32) -> [u8; 4] {
        sample_composite_pixel_from_indices(doc, doc.layers.len(), x, y, &self.layer_indices)
    }
    /// Display sample with one edited layer pixel, without allocating a temporary document.
    pub fn preview(
        &self,
        doc: &Document,
        x: u32,
        y: u32,
        checker: u32,
        edit: (u64, [u8; 4], u8),
    ) -> [u8; 4] {
        self.display(doc, x, y, checker, Some(edit))
    }
    /// Sample the displayed composite directly from the layer tiles.
    pub fn display(
        &self,
        doc: &Document,
        x: u32,
        y: u32,
        checker: u32,
        edit: Option<(u64, [u8; 4], u8)>,
    ) -> [u8; 4] {
        let bg = backdrop(checker, x, y);
        let mut dst = [bg, bg, bg, 255];
        if let Some(guide) = &doc.guide
            && guide.visible
            && let Some(sample) = guide.sample(x, y)
        {
            let a = sample[3] as f32 / 255. * guide.opacity;
            for c in 0..3 {
                dst[c] = (sample[c] as f32 * a + bg as f32 * (1. - a)).round() as u8;
            }
        }
        composite_sample(doc, doc.layers.len(), x, y, &self.layer_indices, dst, edit)
    }
    pub fn sample_below(&self, doc: &Document, layer_index: usize, x: u32, y: u32) -> [u8; 4] {
        sample_composite_pixel_from_indices(
            doc,
            layer_index.min(doc.layers.len()),
            x,
            y,
            &self.layer_indices,
        )
    }
}

#[derive(Clone)]
pub struct LayerSampler {
    layer_index: usize,
    ancestor_indices: Vec<usize>,
}
impl LayerSampler {
    pub fn new(doc: &Document, layer_id: u64) -> Option<Self> {
        let indices: HashMap<_, _> = doc
            .layers
            .iter()
            .enumerate()
            .map(|(index, layer)| (layer.id, index))
            .collect();
        let layer_index = *indices.get(&layer_id)?;
        let layer = &doc.layers[layer_index];
        if layer.kind != LayerKind::Raster {
            return None;
        }
        let mut ancestor_indices = Vec::new();
        let mut parent = layer.parent_id;
        while let Some(parent_id) = parent {
            if ancestor_indices.len() >= doc.layers.len() {
                return None;
            }
            let index = *indices.get(&parent_id)?;
            let group = &doc.layers[index];
            if group.kind != LayerKind::Folder {
                return None;
            }
            ancestor_indices.push(index);
            parent = group.parent_id;
        }
        Some(Self {
            layer_index,
            ancestor_indices,
        })
    }

    fn pixel_and_opacity(
        &self,
        doc: &Document,
        x: u32,
        y: u32,
        visible_folder: Option<u64>,
    ) -> ([u8; 4], f32) {
        if x >= doc.width || y >= doc.height {
            return ([0; 4], 0.);
        }
        let layer = &doc.layers[self.layer_index];
        if !layer.visible {
            return ([0; 4], 0.);
        }
        let mut alpha = layer.opacity.clamp(0.0, 1.0);
        if let Some(mask) = &layer.mask {
            alpha *= mask.pixel_or_tile_default(x, y, [255; 4])[0] as f32 / 255.0;
        }
        for &index in &self.ancestor_indices {
            let group = &doc.layers[index];
            if !group.visible && Some(group.id) != visible_folder {
                return ([0; 4], 0.);
            }
            alpha *= group.opacity.clamp(0.0, 1.0);
            if let Some(mask) = &group.mask {
                alpha *= mask.pixel_or_tile_default(x, y, [255; 4])[0] as f32 / 255.0;
            }
        }
        (
            display_pixel(layer, doc.dpi, x, y, layer.pixels.pixel(x, y)),
            alpha,
        )
    }

    pub fn sample(&self, doc: &Document, x: u32, y: u32) -> [u8; 4] {
        let (mut pixel, alpha) = self.pixel_and_opacity(doc, x, y, None);
        pixel[3] = (pixel[3] as f32 * alpha).round().clamp(0.0, 255.0) as u8;
        pixel
    }
}

pub fn sample_composite_pixel_below(doc: &Document, layer_index: usize, x: u32, y: u32) -> [u8; 4] {
    sample_composite_pixel_from(doc, layer_index.min(doc.layers.len()), x, y)
}

fn sample_composite_pixel_from(doc: &Document, layer_count: usize, x: u32, y: u32) -> [u8; 4] {
    let layer_indices: HashMap<_, _> = doc
        .layers
        .iter()
        .enumerate()
        .map(|(index, layer)| (layer.id, index))
        .collect();
    sample_composite_pixel_from_indices(doc, layer_count, x, y, &layer_indices)
}

fn sample_composite_pixel_from_indices(
    doc: &Document,
    layer_count: usize,
    x: u32,
    y: u32,
    layer_indices: &HashMap<u64, usize>,
) -> [u8; 4] {
    composite_sample(doc, layer_count, x, y, layer_indices, [255; 4], None)
}

fn composite_sample(
    doc: &Document,
    layer_count: usize,
    x: u32,
    y: u32,
    layer_indices: &HashMap<u64, usize>,
    mut dst: [u8; 4],
    edit: Option<(u64, [u8; 4], u8)>,
) -> [u8; 4] {
    if x >= doc.width || y >= doc.height {
        return [0; 4];
    }
    let mut base_alpha = 0.0f32;
    for layer in doc
        .layers
        .iter()
        .take(layer_count)
        .filter(|l| l.kind == LayerKind::Raster)
    {
        let mut visible = layer.visible;
        let mut opacity = layer.opacity.clamp(0., 1.);
        let mut ancestor_masks = Vec::new();
        let mut parent = layer.parent_id;
        let mut depth = 0;
        while let Some(id) = parent {
            if depth > doc.layers.len() {
                break;
            }
            depth += 1;
            if let Some(group) = layer_indices.get(&id).map(|index| &doc.layers[*index]) {
                visible &= group.visible;
                opacity *= group.opacity.clamp(0., 1.);
                if let Some(mask) = &group.mask {
                    ancestor_masks.push(mask);
                }
                parent = group.parent_id;
            } else {
                break;
            }
        }
        if !visible {
            continue;
        }
        let (raw, mask_alpha) =
            if let Some((_, pixel, mask)) = edit.filter(|(id, _, _)| *id == layer.id) {
                (pixel, mask)
            } else {
                (
                    layer.pixels.pixel(x, y),
                    layer
                        .mask
                        .as_ref()
                        .map_or(255, |m| m.pixel_or_tile_default(x, y, [255; 4])[0]),
                )
            };
        let src = display_pixel(layer, doc.dpi, x, y, raw);
        let mut a = src[3] as f32 / 255. * opacity;
        for mask in ancestor_masks {
            a *= mask.pixel_or_tile_default(x, y, [255; 4])[0] as f32 / 255.;
        }
        a *= mask_alpha as f32 / 255.;
        if layer.clipping {
            a *= base_alpha;
        }
        if a == 0. {
            continue;
        }
        for c in 0..3 {
            let mut s = src[c] as f32 / 255.;
            let mut d = dst[c] as f32 / 255.;
            if layer.linear_blend {
                s = srgb_to_linear(s);
                d = srgb_to_linear(d);
            }
            let mixed = blend_channel(layer.blend, s, d);
            let result = mixed * a + d * (1. - a);
            dst[c] = ((if layer.linear_blend {
                linear_to_srgb(result)
            } else {
                result
            }) * 255.)
                .round()
                .clamp(0.0, 255.0) as u8;
        }
        if !layer.clipping {
            base_alpha = a + base_alpha * (1. - a);
        }
    }
    dst
}

#[derive(Clone, Default)]
pub struct Selection {
    pub mask: Vec<u8>,
    pub active: bool,
}
impl Selection {
    /// Bounding rectangle of nonzero selected pixels in document coordinates.
    pub fn bounds(&self, width: u32, height: u32) -> Option<[u32; 4]> {
        if !self.active || width == 0 || self.mask.len() != width as usize * height as usize {
            return None;
        }
        let mut bounds: Option<[u32; 4]> = None;
        for (y, row) in self.mask.chunks_exact(width as usize).enumerate() {
            if let Some(left) = row.iter().position(|&a| a != 0) {
                let right = row.iter().rposition(|&a| a != 0).unwrap();
                let y = y as u32;
                let b = bounds.get_or_insert([left as u32, y, right as u32, y]);
                b[0] = b[0].min(left as u32);
                b[2] = b[2].max(right as u32);
                b[3] = y;
            }
        }
        bounds.map(|[x, y, r, b]| [x, y, r - x + 1, b - y + 1])
    }
    pub fn clear(&mut self) {
        self.active = false;
        self.mask.clear()
    }
    pub fn invert(&mut self, width: u32, height: u32) {
        if !self.active {
            self.mask = vec![255; (width * height) as usize];
            self.active = true;
            return;
        }
        self.mask.resize((width * height) as usize, 0);
        for value in &mut self.mask {
            *value = 255 - *value;
        }
    }
    pub fn expand(&mut self, width: u32, height: u32, radius: u32) {
        self.morph(width, height, radius, true);
    }
    pub fn shrink(&mut self, width: u32, height: u32, radius: u32) {
        self.morph(width, height, radius, false);
    }
    pub fn feather(&mut self, width: u32, height: u32, radius: u32) {
        if !self.active || width == 0 || height == 0 || radius == 0 {
            return;
        }
        let len = (width as usize).saturating_mul(height as usize);
        self.mask.resize(len, 0);
        let radius = radius.min(64) as i32;
        let sigma = (radius as f32 * 0.5).max(0.5);
        let mut kernel = (-radius..=radius)
            .map(|offset| (-(offset * offset) as f32 / (2.0 * sigma * sigma)).exp())
            .collect::<Vec<_>>();
        let total = kernel.iter().sum::<f32>().max(f32::EPSILON);
        kernel.iter_mut().for_each(|weight| *weight /= total);
        let (w, h) = (width as usize, height as usize);
        let window = radius as usize * 2 + 1;
        let mut rows = std::collections::VecDeque::<Vec<u8>>::with_capacity(window);
        let mut horizontal = vec![0u8; w];
        for source_y in 0..h + radius as usize {
            if source_y < h {
                for (x, output) in horizontal.iter_mut().enumerate() {
                    let mut value = 0.0;
                    for (k, &weight) in (-radius..=radius).zip(&kernel) {
                        let sx = (x as i32 + k).clamp(0, w as i32 - 1) as usize;
                        value += self.mask[source_y * w + sx] as f32 * weight;
                    }
                    *output = value.round().clamp(0.0, 255.0) as u8;
                }
            }
            if rows.len() == window {
                rows.pop_front();
            }
            rows.push_back(horizontal.clone());
            if source_y >= radius as usize {
                let y = source_y - radius as usize;
                let first_row = source_y + 1 - rows.len();
                let row = &mut self.mask[y * w..(y + 1) * w];
                for (x, output) in row.iter_mut().enumerate() {
                    let mut value = 0.0;
                    for (offset, &weight) in (-radius..=radius).zip(&kernel) {
                        let sy = (y as i32 + offset).clamp(0, h as i32 - 1) as usize;
                        value += rows[sy - first_row][x] as f32 * weight;
                    }
                    *output = value.round().clamp(0.0, 255.0) as u8;
                }
            }
        }
    }
    fn morph(&mut self, width: u32, height: u32, radius: u32, dilate: bool) {
        if !self.active || width == 0 || height == 0 || radius == 0 {
            return;
        }
        self.mask.resize((width * height) as usize, 0);
        let r = radius.min(128) as usize;
        let (w, h) = (width as usize, height as usize);
        let full_window = 2 * r + 1;
        let mut prefix = vec![0u32; w + 1];
        let mut horizontal_row = vec![0u8; w];
        let mut vertical_counts = vec![0u32; w];
        let mut rows = std::collections::VecDeque::<Vec<u8>>::with_capacity(full_window);
        for source_y in 0..h + r {
            if source_y < h {
                prefix[0] = 0;
                for x in 0..w {
                    prefix[x + 1] = prefix[x] + u32::from(self.mask[source_y * w + x] != 0);
                }
                for (x, output) in horizontal_row.iter_mut().enumerate() {
                    let lo = x.saturating_sub(r);
                    let hi = (x + r + 1).min(w);
                    let count = prefix[hi] - prefix[lo];
                    *output = if (dilate && count > 0) || (!dilate && count == full_window as u32) {
                        255
                    } else {
                        0
                    };
                }
            } else {
                horizontal_row.fill(0);
            }
            if rows.len() == full_window {
                let expired = rows.pop_front().expect("full morphology row window");
                for (count, value) in vertical_counts.iter_mut().zip(expired) {
                    *count -= u32::from(value != 0);
                }
            }
            for (count, value) in vertical_counts.iter_mut().zip(&horizontal_row) {
                *count += u32::from(*value != 0);
            }
            rows.push_back(horizontal_row.clone());
            if source_y >= r {
                let y = source_y - r;
                let edge = y < r || y + r >= h;
                let row = &mut self.mask[y * w..(y + 1) * w];
                for (x, output) in row.iter_mut().enumerate() {
                    let selected = if dilate {
                        vertical_counts[x] > 0
                    } else {
                        !edge && vertical_counts[x] == full_window as u32
                    };
                    *output = if selected { 255 } else { 0 };
                }
            }
        }
    }
    pub fn rectangle(&mut self, w: u32, h: u32, a: (i32, i32), b: (i32, i32)) {
        self.mask = vec![0; (w * h) as usize];
        let (x0, x1) = (a.0.min(b.0).max(0), a.0.max(b.0).min(w as i32 - 1));
        let (y0, y1) = (a.1.min(b.1).max(0), a.1.max(b.1).min(h as i32 - 1));
        for y in y0..=y1 {
            for x in x0..=x1 {
                self.mask[(y as u32 * w + x as u32) as usize] = 255;
            }
        }
        self.active = true
    }
    pub fn ellipse(&mut self, w: u32, h: u32, a: (i32, i32), b: (i32, i32)) {
        self.mask = vec![0; (w * h) as usize];
        if w == 0 || h == 0 {
            self.active = false;
            return;
        }
        let cx = (a.0 + b.0) as f32 / 2.;
        let cy = (a.1 + b.1) as f32 / 2.;
        let rx = ((a.0 - b.0).abs() as f32 / 2.).max(0.5);
        let ry = ((a.1 - b.1).abs() as f32 / 2.).max(0.5);
        let x0 = ((cx - rx).floor() as i32).clamp(0, w as i32 - 1) as u32;
        let x1 = ((cx + rx).ceil() as i32).clamp(0, w as i32 - 1) as u32;
        let y0 = ((cy - ry).floor() as i32).clamp(0, h as i32 - 1) as u32;
        let y1 = ((cy + ry).ceil() as i32).clamp(0, h as i32 - 1) as u32;
        if cx + rx < 0.0 || cy + ry < 0.0 || cx - rx >= w as f32 || cy - ry >= h as f32 {
            self.active = true;
            return;
        }
        for y in y0..=y1 {
            for x in x0..=x1 {
                let dx = (x as f32 - cx) / rx;
                let dy = (y as f32 - cy) / ry;
                if dx * dx + dy * dy <= 1. {
                    self.mask[(y * w + x) as usize] = 255;
                }
            }
        }
        self.active = true
    }
    pub fn polygon(&mut self, w: u32, h: u32, points: &[(i32, i32)]) {
        self.mask = vec![0; (w * h) as usize];
        if points.len() < 3 {
            self.active = false;
            return;
        }
        if w == 0 || h == 0 {
            self.active = false;
            return;
        }
        let left = points
            .iter()
            .map(|p| p.0)
            .min()
            .unwrap_or(0)
            .clamp(0, w as i32 - 1);
        let right = points
            .iter()
            .map(|p| p.0)
            .max()
            .unwrap_or(-1)
            .clamp(0, w as i32 - 1);
        let top = points
            .iter()
            .map(|p| p.1)
            .min()
            .unwrap_or(0)
            .clamp(0, h as i32 - 1);
        let bottom = points
            .iter()
            .map(|p| p.1)
            .max()
            .unwrap_or(-1)
            .clamp(0, h as i32 - 1);
        if left > right || top > bottom {
            self.active = true;
            return;
        }
        for y in top..=bottom {
            for x in left..=right {
                let mut inside = false;
                let mut j = points.len() - 1;
                for i in 0..points.len() {
                    let (xi, yi) = points[i];
                    let (xj, yj) = points[j];
                    if (yi > y) != (yj > y)
                        && (x as f32)
                            < (xj - xi) as f32 * (y - yi) as f32 / (yj - yi) as f32 + xi as f32
                    {
                        inside = !inside;
                    }
                    j = i;
                }
                if inside {
                    self.mask[(y as u32 * w + x as u32) as usize] = 255;
                }
            }
        }
        self.active = true;
    }
    pub fn color_range(
        &mut self,
        layer: &Layer,
        width: u32,
        height: u32,
        color: [u8; 4],
        tolerance: u8,
    ) {
        self.mask = vec![0; (width * height) as usize];
        let threshold = (tolerance as u32).pow(2) * 4;
        for y in 0..height {
            for x in 0..width {
                let pixel = layer.pixels.pixel(x, y);
                let distance = (0..4)
                    .map(|channel| {
                        (pixel[channel] as i32 - color[channel] as i32)
                            .unsigned_abs()
                            .pow(2)
                    })
                    .sum::<u32>();
                if distance <= threshold {
                    self.mask[(y * width + x) as usize] = 255;
                }
            }
        }
        self.active = true;
    }
    pub fn color_range_pixels(
        &mut self,
        pixels: &[u8],
        width: u32,
        height: u32,
        color: [u8; 4],
        tolerance: u8,
    ) {
        self.mask = vec![0; (width * height) as usize];
        let threshold = (tolerance as u32).pow(2) * 4;
        for i in 0..(width * height) as usize {
            let Some(px) = pixels.get(i * 4..i * 4 + 4) else {
                break;
            };
            let distance = (0..4)
                .map(|c| (px[c] as i32 - color[c] as i32).unsigned_abs().pow(2))
                .sum::<u32>();
            if distance <= threshold {
                self.mask[i] = 255;
            }
        }
        self.active = true;
        let _ = (width, height);
    }
    pub fn contiguous_color(
        &mut self,
        layer: &Layer,
        width: u32,
        height: u32,
        x: u32,
        y: u32,
        tolerance: u8,
    ) {
        self.mask = vec![0; (width * height) as usize];
        if x >= width || y >= height {
            self.active = false;
            return;
        }
        let target = layer.pixels.pixel(x, y);
        let threshold = (tolerance as u32).pow(2) * 4;
        let mut stack = vec![(x, y)];
        while let Some((cx, cy)) = stack.pop() {
            let index = (cy * width + cx) as usize;
            if self.mask[index] != 0 {
                continue;
            }
            let pixel = layer.pixels.pixel(cx, cy);
            let distance = (0..4)
                .map(|channel| {
                    (pixel[channel] as i32 - target[channel] as i32)
                        .unsigned_abs()
                        .pow(2)
                })
                .sum::<u32>();
            if distance > threshold {
                continue;
            }
            self.mask[index] = 255;
            if cx > 0 {
                stack.push((cx - 1, cy));
            }
            if cx + 1 < width {
                stack.push((cx + 1, cy));
            }
            if cy > 0 {
                stack.push((cx, cy - 1));
            }
            if cy + 1 < height {
                stack.push((cx, cy + 1));
            }
        }
        self.active = true;
    }
    pub fn contiguous_color_pixels(
        &mut self,
        pixels: &[u8],
        width: u32,
        height: u32,
        x: u32,
        y: u32,
        tolerance: u8,
    ) {
        self.mask = vec![0; (width * height) as usize];
        if x >= width || y >= height {
            self.active = false;
            return;
        }
        let start = ((y * width + x) * 4) as usize;
        let Some(target) = pixels.get(start..start + 4) else {
            self.active = false;
            return;
        };
        let threshold = (tolerance as u32).pow(2) * 4;
        let mut stack = vec![(x, y)];
        while let Some((cx, cy)) = stack.pop() {
            let index = (cy * width + cx) as usize;
            if self.mask[index] != 0 {
                continue;
            }
            let i = index * 4;
            let Some(pixel) = pixels.get(i..i + 4) else {
                continue;
            };
            let distance = (0..4)
                .map(|c| (pixel[c] as i32 - target[c] as i32).unsigned_abs().pow(2))
                .sum::<u32>();
            if distance > threshold {
                continue;
            }
            self.mask[index] = 255;
            if cx > 0 {
                stack.push((cx - 1, cy));
            }
            if cx + 1 < width {
                stack.push((cx + 1, cy));
            }
            if cy > 0 {
                stack.push((cx, cy - 1));
            }
            if cy + 1 < height {
                stack.push((cx, cy + 1));
            }
        }
        self.active = true;
    }
}
pub fn translate_selection(
    layer: &mut Layer,
    mask: &mut Selection,
    width: u32,
    height: u32,
    dx: i32,
    dy: i32,
) {
    if layer.alpha_lock && !layer.is_vector() {
        return;
    }
    if !mask.active {
        layer.pixels =
            translated_pixels(&layer.pixels, width, height, width, height, dx, dy, false);
        if let Some(layer_mask) = &layer.mask {
            layer.mask = Some(translated_pixels(
                layer_mask, width, height, width, height, dx, dy, true,
            ));
        }
        return;
    }
    if dx == 0 && dy == 0 {
        return;
    }
    let original = layer.pixels.clone();
    let original_layer_mask = layer.mask.clone();
    let mut next = original.clone();
    let mut next_layer_mask = original_layer_mask.clone();
    let mut next_mask = vec![0; mask.mask.len()];
    let mut moves = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let src = (y * width + x) as usize;
            let coverage = mask.mask.get(src).copied().unwrap_or(0);
            if coverage == 0 {
                continue;
            }
            let tx = x as i32 + dx;
            let ty = y as i32 + dy;
            let dst = (tx >= 0 && ty >= 0 && tx < width as i32 && ty < height as i32)
                .then(|| (ty as u32 * width + tx as u32) as usize);
            moves.push((src, dst, coverage));
        }
    }
    for &(src, _, coverage) in &moves {
        let (x, y) = (src as u32 % width, src as u32 / width);
        let mut pixel = original.pixel(x, y);
        pixel[3] = (pixel[3] as f32 * (1.0 - coverage as f32 / 255.0)).round() as u8;
        if pixel[3] == 0 {
            pixel[..3].fill(0);
        }
        next.set_pixel(x, y, pixel);
        // A feathered selection leaves paint at its source. Keep that paint
        // under its original mask; clearing the mask would reveal it.
        if coverage == 255
            && let Some(layer_mask) = &mut next_layer_mask
        {
            layer_mask.set_mask_pixel(x, y, [255; 4]);
        }
    }
    for (src, dst, coverage) in moves {
        let Some(dst) = dst else {
            continue;
        };
        let src_px = original.pixel(src as u32 % width, src as u32 / width);
        let destination_px = next.pixel(dst as u32 % width, dst as u32 / width);
        let mut dst_px = destination_px;
        let source_alpha = src_px[3] as f32 / 255.0 * coverage as f32 / 255.0;
        let destination_alpha = dst_px[3] as f32 / 255.0;
        let output_alpha = source_alpha + destination_alpha * (1.0 - source_alpha);
        if output_alpha > 0.0 {
            for channel in 0..3 {
                dst_px[channel] = ((src_px[channel] as f32 * source_alpha
                    + dst_px[channel] as f32 * destination_alpha * (1.0 - source_alpha))
                    / output_alpha)
                    .round()
                    .clamp(0.0, 255.0) as u8;
            }
            dst_px[3] = (output_alpha * 255.0).round().clamp(0.0, 255.0) as u8;
        }
        next_mask[dst] = next_mask[dst].max(coverage);
        if let Some(layer_mask) = &mut next_layer_mask {
            let source_mask = original_layer_mask
                .as_ref()
                .map(|source| {
                    source.pixel_or_tile_default(src as u32 % width, src as u32 / width, [255; 4])
                })
                .unwrap_or([255; 4]);
            let destination_mask =
                layer_mask.pixel_or_tile_default(dst as u32 % width, dst as u32 / width, [255; 4]);
            let output_mask = if source_mask[0] == 255 && destination_mask[0] == 255 {
                // Preserve the existing unmasked paint and sparse-white mask
                // result exactly.
                source_mask
            } else {
                let visible_source_alpha = source_alpha * source_mask[0] as f32 / 255.0;
                let visible_destination_alpha =
                    destination_alpha * destination_mask[0] as f32 / 255.0;
                let visible_output_alpha =
                    visible_source_alpha + visible_destination_alpha * (1.0 - visible_source_alpha);
                if visible_output_alpha > 0.0 {
                    for channel in 0..3 {
                        dst_px[channel] = ((src_px[channel] as f32 * visible_source_alpha
                            + destination_px[channel] as f32
                                * visible_destination_alpha
                                * (1.0 - visible_source_alpha))
                            / visible_output_alpha)
                            .round()
                            .clamp(0.0, 255.0) as u8;
                    }
                }
                // Keep raw alpha's existing encoding and distribute the
                // visible alpha into its mask. Use the rounded raw alpha as
                // denominator so small coverages do not become too opaque.
                // One RGBA+mask cannot also keep a separate hidden color at
                // a collision; the documented visible source-over wins.
                let value = if dst_px[3] == 0 {
                    source_mask[0]
                } else {
                    (visible_output_alpha * 255.0 * 255.0 / dst_px[3] as f32)
                        .round()
                        .clamp(0.0, 255.0) as u8
                };
                [value; 4]
            };
            layer_mask.set_mask_pixel(dst as u32 % width, dst as u32 / width, output_mask);
        }
        next.set_pixel(dst as u32 % width, dst as u32 / width, dst_px);
    }
    layer.pixels = next;
    layer.mask = next_layer_mask;
    mask.mask = next_mask;
    layer.pixels.prune_empty_tiles();
    if let Some(layer_mask) = &mut layer.mask {
        layer_mask.prune_white_tiles();
    }
}

#[allow(clippy::too_many_arguments)] // The transform is defined by an explicit matrix-like parameter set.
pub fn transform_selection(
    layer: &mut Layer,
    selection: &mut Selection,
    width: u32,
    height: u32,
    scale_x: f32,
    scale_y: f32,
    angle: f32,
    history: &mut History,
) {
    transform_selection_offset(
        layer, selection, width, height, scale_x, scale_y, angle, [0.; 2], history,
    );
}

/// Transforms selected pixels about their centre and translates the result in one sampling pass.
#[allow(clippy::too_many_arguments)]
pub fn transform_selection_offset(
    layer: &mut Layer,
    selection: &mut Selection,
    width: u32,
    height: u32,
    scale_x: f32,
    scale_y: f32,
    angle: f32,
    offset: [f32; 2],
    history: &mut History,
) {
    if (width, height) != (layer.pixels.width, layer.pixels.height) || layer.alpha_lock {
        return;
    }
    if let Some(map) = WarpMap::affine(layer, selection, [scale_x, scale_y], angle, offset) {
        map.apply(layer, selection, history);
    }
}

/// Bilinear four-corner mesh warp. Offsets are ordered top-left, top-right,
/// bottom-left, bottom-right in canvas pixels.
pub fn mesh_warp(
    layer: &mut Layer,
    selection: &mut Selection,
    width: u32,
    height: u32,
    offsets: [(f32, f32); 4],
    history: &mut History,
) {
    let grid = offsets.map(|(x, y)| [x, y]);
    mesh_warp_grid(layer, selection, width, height, 2, 2, &grid, history);
}

#[derive(Default)]
struct WarpSample {
    coverage: f64,
    raw: [f64; 4],
    visible: [f64; 4],
    mask_value: f64,
}

// Selection and layer-mask coverage belong to each interpolation tap,
// before its colour is premultiplied and averaged.
fn bilinear_warp_sample(
    pixels: &TilePixels,
    mask: Option<&TilePixels>,
    selection: Option<&[u8]>,
    width: u32,
    height: u32,
    x: f64,
    y: f64,
) -> WarpSample {
    let x0 = x.floor() as i64;
    let y0 = y.floor() as i64;
    let x1 = x0 + 1;
    let y1 = y0 + 1;
    let fx = (x - x.floor()).clamp(0.0, 1.0);
    let fy = (y - y.floor()).clamp(0.0, 1.0);
    let mut out = WarpSample::default();
    for (sx, sy, weight) in [
        (x0, y0, (1.0 - fx) * (1.0 - fy)),
        (x1, y0, fx * (1.0 - fy)),
        (x0, y1, (1.0 - fx) * fy),
        (x1, y1, fx * fy),
    ] {
        if sx < 0 || sy < 0 || sx >= i64::from(width) || sy >= i64::from(height) || weight == 0. {
            continue;
        }
        let (sx, sy) = (sx as u32, sy as u32);
        let selected = selection.map_or(1.0, |selection| {
            f64::from(
                selection
                    .get((sy * width + sx) as usize)
                    .copied()
                    .unwrap_or(0),
            ) / 255.0
        });
        let weight = weight * selected;
        let pixel = pixels.pixel_or_tile_default(sx, sy, [0; 4]);
        let mask_value = mask.map_or(255, |mask| mask.pixel_or_tile_default(sx, sy, [255; 4])[0]);
        let raw = f64::from(pixel[3]) / 255.0 * weight;
        let visible = raw * (f64::from(mask_value) / 255.0);
        out.raw[3] += raw;
        out.visible[3] += visible;
        for (channel, &colour) in pixel[..3].iter().enumerate() {
            out.raw[channel] += f64::from(colour) * raw;
            out.visible[channel] += f64::from(colour) * visible;
        }
        out.mask_value += f64::from(mask_value) * weight;
        out.coverage += weight;
    }
    if out.coverage > 0.0 {
        out.mask_value /= out.coverage;
    }
    out
}

fn composite_warp_sample(
    sample: WarpSample,
    destination: [u8; 4],
    destination_mask: u8,
    retained: f64,
) -> ([u8; 4], u8) {
    // Compose raw and mask-visible alpha separately; encode their ratio only
    // after source-over so a hidden source cannot hide a visible destination.
    let destination_raw = f64::from(destination[3]) / 255.0 * retained;
    let destination_visible = destination_raw * (f64::from(destination_mask) / 255.0);
    // Coverage first fills the hole left by the cut. Only the excess
    // overlaps retained paint, at the incoming sample's intrinsic opacity.
    let overlap = if retained > 0. && sample.coverage > 0. {
        ((sample.coverage - (1. - retained)) / retained).clamp(0., 1.) / sample.coverage
    } else {
        0.
    };
    let destination_raw = destination_raw * (1. - overlap * sample.raw[3]);
    let destination_visible = destination_visible * (1. - overlap * sample.visible[3]);
    let raw = (sample.raw[3] + destination_raw).clamp(0., 1.);
    let visible = (sample.visible[3] + destination_visible).clamp(0., 1.);
    let mut pixel = [0; 4];
    pixel[3] = (raw * 255.0).round().clamp(0.0, 255.0) as u8;
    for channel in 0..3 {
        let colour = if visible > 0.0 {
            (sample.visible[channel] + f64::from(destination[channel]) * destination_visible)
                / visible
        } else if raw > 0.0 {
            (sample.raw[channel] + f64::from(destination[channel]) * destination_raw) / raw
        } else {
            0.0
        };
        pixel[channel] = colour.round().clamp(0.0, 255.0) as u8;
    }
    let mask = if pixel[3] == 0 {
        sample.mask_value.round().clamp(0.0, 255.0) as u8
    } else if visible == raw {
        255
    } else {
        (visible * 255.0 * 255.0 / f64::from(pixel[3]))
            .round()
            .clamp(0.0, 255.0) as u8
    };
    (pixel, mask)
}

/// Warp a regular grid of displacement controls. Offsets are row-major and
/// define a piecewise-bilinear displacement field over the selected bounds.
#[allow(clippy::too_many_arguments)] // Includes document, selection, grid dimensions, points, and history.
pub fn mesh_warp_grid(
    layer: &mut Layer,
    selection: &mut Selection,
    width: u32,
    height: u32,
    columns: usize,
    rows: usize,
    offsets: &[[f32; 2]],
    history: &mut History,
) {
    if (width, height) != (layer.pixels.width, layer.pixels.height) || layer.alpha_lock {
        return;
    }
    if let Some(map) = WarpMap::mesh(layer, selection, [columns, rows], offsets) {
        map.apply(layer, selection, history);
    }
}
// Dilate each occupied tile and merge overlaps within each destination
// tile. Distant strokes leave the gap between them out of both passes.
fn filter_regions(pixels: &TilePixels, radius: u32) -> impl Iterator<Item = [u32; 4]> {
    let mut regions = HashMap::<(u32, u32), [u32; 4]>::new();
    for &(tx, ty) in pixels.tiles.keys() {
        let x = tx.saturating_mul(TILE_SIZE);
        let y = ty.saturating_mul(TILE_SIZE);
        if x >= pixels.width || y >= pixels.height {
            continue;
        }
        let x0 = x.saturating_sub(radius);
        let y0 = y.saturating_sub(radius);
        let x1 = (x + TILE_SIZE + radius).min(pixels.width);
        let y1 = (y + TILE_SIZE + radius).min(pixels.height);
        for row in y0 / TILE_SIZE..y1.div_ceil(TILE_SIZE) {
            for col in x0 / TILE_SIZE..x1.div_ceil(TILE_SIZE) {
                let left = col * TILE_SIZE;
                let top = row * TILE_SIZE;
                let bounds = regions.entry((col, row)).or_insert([x1, y1, x0, y0]);
                bounds[0] = bounds[0].min(x0.max(left));
                bounds[1] = bounds[1].min(y0.max(top));
                bounds[2] = bounds[2].max(x1.min(left + TILE_SIZE));
                bounds[3] = bounds[3].max(y1.min(top + TILE_SIZE));
            }
        }
    }
    regions.into_values()
}

pub fn gaussian_blur(layer: &mut Layer, width: u32, height: u32, radius: u32) {
    if radius == 0 || (width, height) != (layer.pixels.width, layer.pixels.height) {
        return;
    }
    let src = layer.pixels.clone();
    let r = radius.min(32) as i32;
    let sigma = (r as f32 / 2.0).max(0.5);
    let weights: Vec<f32> = (-r..=r)
        .map(|offset| (-0.5 * (offset as f32 / sigma).powi(2)).exp())
        .collect();
    let weight_sum: f32 = weights.iter().sum();
    // One row of input and one tile plus its vertical halo, reused across
    // regions. Clamp samples at document edges, never at tile boundaries.
    let mut line = Vec::new();
    let mut horizontal = Vec::new();
    for [x0, y0, x1, y1] in filter_regions(&src, r as u32) {
        horizontal.clear();
        let stride = (x1 - x0) as usize;
        for y in y0 as i32 - r..y1 as i32 + r {
            let yy = y.clamp(0, height as i32 - 1) as u32;
            line.clear();
            line.extend(
                (x0 as i32 - r..x1 as i32 + r)
                    .map(|x| src.pixel(x.clamp(0, width as i32 - 1) as u32, yy)),
            );
            for window in line.windows(weights.len()) {
                let mut sum = [0.0f32; 4];
                for (px, &weight) in window.iter().zip(&weights) {
                    let alpha = px[3] as f32 / 255.0;
                    for c in 0..3 {
                        sum[c] += px[c] as f32 * alpha * weight;
                    }
                    sum[3] += px[3] as f32 * weight;
                }
                horizontal.push(sum.map(|v| (v / weight_sum).round().clamp(0.0, 255.0) as u8));
            }
        }
        for y in y0..y1 {
            for x in x0..x1 {
                let start = (y - y0) as usize * stride + (x - x0) as usize;
                let mut sum = [0.0f32; 4];
                for (k, &weight) in weights.iter().enumerate() {
                    let px = horizontal[start + k * stride];
                    for c in 0..4 {
                        sum[c] += px[c] as f32 * weight;
                    }
                }
                let alpha = (sum[3] / weight_sum).clamp(0.0, 255.0);
                let mut out = [0, 0, 0, alpha.round() as u8];
                if alpha > 0.0 {
                    for c in 0..3 {
                        let premultiplied = sum[c] / weight_sum;
                        out[c] = (premultiplied * 255.0 / alpha).round().clamp(0.0, 255.0) as u8;
                    }
                }
                if out != src.pixel(x, y) {
                    layer.pixels.set_pixel(x, y, out);
                }
            }
        }
    }
    layer.pixels.prune_empty_tiles();
}

pub fn sharpen(layer: &mut Layer, width: u32, height: u32, amount: f32) {
    if (width, height) != (layer.pixels.width, layer.pixels.height) {
        return;
    }
    let src = layer.pixels.clone();
    for [x0, y0, x1, y1] in filter_regions(&src, 1) {
        for y in y0.max(1)..y1.min(height.saturating_sub(1)) {
            for x in x0.max(1)..x1.min(width.saturating_sub(1)) {
                let pixel = src.pixel(x, y);
                if pixel == [0; 4] && amount >= 0.0 {
                    continue;
                }
                let left = src.pixel(x - 1, y);
                let right = src.pixel(x + 1, y);
                let up = src.pixel(x, y - 1);
                let down = src.pixel(x, y + 1);
                let mut out = pixel;
                for c in 0..3 {
                    let center = pixel[c] as f32;
                    let neighbors =
                        left[c] as f32 + right[c] as f32 + up[c] as f32 + down[c] as f32;
                    out[c] = (center + (center * 4. - neighbors) * amount)
                        .round()
                        .clamp(0., 255.) as u8;
                }
                if out != pixel {
                    layer.pixels.set_pixel(x, y, out);
                }
            }
        }
    }
    layer.pixels.prune_empty_tiles();
}

// Edge tiles can have nonzero padding (for example, after fill_shared).
// Only the part inside the document participates in an adjustment.
fn tile_extent(width: u32, height: u32, (tx, ty): (u32, u32)) -> (usize, usize) {
    let span = |n: u32, tile: u32| {
        n.saturating_sub(tile.saturating_mul(TILE_SIZE))
            .min(TILE_SIZE) as usize
    };
    (span(width, tx), span(height, ty))
}

fn adjust_painted_pixels(layer: &mut Layer, mut adjust: impl FnMut(&mut [u8; 4])) {
    let mut visit = |tile: &mut Arc<Vec<u8>>, (cols, rows): (usize, usize)| {
        // Do not copy a shared 256 KiB tile if there is nothing to adjust.
        if Arc::strong_count(tile) > 1 && !tile.chunks_exact(4).any(|px| px[3] != 0) {
            return;
        }
        let (pixels, _) = Arc::make_mut(tile).as_chunks_mut::<4>();
        for row in pixels.chunks_exact_mut(TILE_SIZE as usize).take(rows) {
            for pixel in &mut row[..cols] {
                if pixel[3] != 0 {
                    adjust(pixel);
                }
            }
        }
    };
    let (width, height) = (layer.pixels.width, layer.pixels.height);
    if width.is_multiple_of(TILE_SIZE) && height.is_multiple_of(TILE_SIZE) {
        for tile in layer.pixels.tiles.values_mut() {
            visit(tile, (TILE_SIZE as usize, TILE_SIZE as usize));
        }
    } else {
        for (&key, tile) in &mut layer.pixels.tiles {
            visit(tile, tile_extent(width, height, key));
        }
    }
    layer.pixels.prune_empty_tiles();
}

fn apply_rgb_lut(layer: &mut Layer, lut: [u8; 256]) {
    adjust_painted_pixels(layer, |px| {
        for channel in &mut px[..3] {
            *channel = lut[*channel as usize];
        }
    });
}

pub fn auto_levels(layer: &mut Layer) {
    let mut low = [255u8; 3];
    let mut high = [0u8; 3];
    for (&key, tile) in &layer.pixels.tiles {
        let (cols, rows) = tile_extent(layer.pixels.width, layer.pixels.height, key);
        for row in tile.chunks_exact(TILE_SIZE as usize * 4).take(rows) {
            for px in row[..cols * 4].chunks_exact(4) {
                if px[3] != 0 {
                    for c in 0..3 {
                        low[c] = low[c].min(px[c]);
                        high[c] = high[c].max(px[c]);
                    }
                }
            }
        }
    }
    adjust_painted_pixels(layer, |px| {
        for c in 0..3 {
            let range = high[c].saturating_sub(low[c]);
            if range != 0 {
                px[c] = ((px[c].saturating_sub(low[c]) as u16 * 255) / range as u16) as u8;
            }
        }
    });
}
pub fn levels(
    layer: &mut Layer,
    input_black: f32,
    input_white: f32,
    gamma: f32,
    output_black: f32,
    output_white: f32,
) {
    let black = input_black.clamp(0.0, 1.0 - 1.0 / 255.0);
    let white = input_white.clamp(black + 1.0 / 255.0, 1.0);
    let range = (white - black).max(1.0 / 255.0);
    let gamma = gamma.clamp(0.1, 4.0);
    let out_black = output_black.clamp(0.0, 1.0);
    let out_white = output_white.clamp(out_black, 1.0);
    let lut = std::array::from_fn(|i| {
        let input = (i as f32 / 255.0 - black) / range;
        let normalized = input.clamp(0.0, 1.0).powf(1.0 / gamma);
        ((out_black + normalized * (out_white - out_black)) * 255.0)
            .round()
            .clamp(0.0, 255.0) as u8
    });
    apply_rgb_lut(layer, lut);
}
pub fn hue_saturation(layer: &mut Layer, hue_degrees: f32, saturation_scale: f32) {
    let shift = hue_degrees.rem_euclid(360.) / 60.;
    adjust_painted_pixels(layer, |px| {
        let (r, g, b) = (
            px[0] as f32 / 255.,
            px[1] as f32 / 255.,
            px[2] as f32 / 255.,
        );
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let delta = max - min;
        let mut h = if delta == 0. {
            0.
        } else if max == r {
            ((g - b) / delta).rem_euclid(6.)
        } else if max == g {
            (b - r) / delta + 2.
        } else {
            (r - g) / delta + 4.
        };
        h = (h + shift).rem_euclid(6.);
        let s = if max == 0. {
            0.
        } else {
            (delta / max * saturation_scale.max(0.)).clamp(0.0, 1.0)
        };
        let c = max * s;
        let x = c * (1. - ((h.rem_euclid(2.) - 1.).abs()));
        let m = max - c;
        let (r1, g1, b1) = match h as u8 {
            0 => (c, x, 0.),
            1 => (x, c, 0.),
            2 => (0., c, x),
            3 => (0., x, c),
            4 => (x, 0., c),
            _ => (c, 0., x),
        };
        px[0] = ((r1 + m) * 255.).round().clamp(0., 255.) as u8;
        px[1] = ((g1 + m) * 255.).round().clamp(0., 255.) as u8;
        px[2] = ((b1 + m) * 255.).round().clamp(0., 255.) as u8;
    });
}
pub fn color_adjust(
    layer: &mut Layer,
    brightness: f32,
    contrast: f32,
    saturation: f32,
    gamma: f32,
) {
    let g = gamma.clamp(0.1, 4.0);
    let saturation = saturation.clamp(0., 3.);
    let lut: [f32; 256] = std::array::from_fn(|i| {
        let curved = (i as f32 / 255.).powf(1. / g);
        ((curved - 0.5) * (1. + contrast.clamp(-0.95, 2.)) + 0.5 + brightness).clamp(0., 1.)
    });
    let byte = |v: f32| (v * 255.).round().clamp(0., 255.) as u8;
    // Neutral saturation usually permits a direct byte lookup. Near a
    // half-byte boundary, l + (channel - l) can round differently.
    if saturation == 1.
        && lut
            .iter()
            .all(|&v| byte(v - f32::EPSILON) == byte(v + f32::EPSILON))
    {
        apply_rgb_lut(layer, lut.map(byte));
        return;
    }
    // Keep the unrounded channels for the luminance and saturation mix.
    adjust_painted_pixels(layer, |px| {
        let rgb = [px[0], px[1], px[2]].map(|v| lut[v as usize]);
        let l = rgb[0] * 0.2126 + rgb[1] * 0.7152 + rgb[2] * 0.0722;
        for (c, channel) in rgb.iter().enumerate() {
            px[c] = byte(l + (channel - l) * saturation);
        }
    });
}
/// Apply an RGB tone curve described by five evenly spaced control values.
/// Applies the smooth tone curve through `points` (see
/// [`filters::tone_curve_value`]) to the colour of every painted pixel.
pub fn apply_tone_curve(layer: &mut Layer, points: [f32; 5]) {
    let lut = std::array::from_fn(|i| {
        (filters::tone_curve_value(points, i as f32 / 255.0) * 255.).round() as u8
    });
    apply_rgb_lut(layer, lut);
}

#[cfg(test)]
mod sparse_filter_tests {
    use super::*;

    #[test]
    fn dense_rows_clip_edge_tiles_and_discard_only_transparent_imports() {
        let (w, h) = (259u32, 257u32);
        let mut dense = vec![0; (w * h * 4) as usize];
        let mut expected = TilePixels::new(w, h);
        for (x, y) in [(0, 0), (255, 0), (256, 0), (257, 256)] {
            let px = [x as u8, y as u8, 9, 137];
            let i = ((y * w + x) * 4) as usize;
            dense[i..i + 4].copy_from_slice(&px);
            expected.set_pixel(x, y, px);
        }
        let clean = dense.clone();
        dense[4..8].copy_from_slice(&[255, 255, 255, 0]);
        let end = dense.len();
        dense[end - 4..].fill(255);
        let mut actual = TilePixels::from_dense(w, h, &dense[..end - 1]);
        assert_eq!(actual.tile_keys(), expected.tile_keys());
        assert_eq!(actual.to_dense(), clean);
        actual.set_pixel(1, 0, [99, 88, 77, 0]);
        assert_eq!(&actual.to_dense()[4..8], &[99, 88, 77, 0]);
    }

    #[test]
    fn sparse_adjustments_ignore_padding_and_preserve_hidden_rgb_and_shared_pixels() {
        let mut layer = Layer::new(1, "edge", 513, 257);
        layer
            .pixels
            .ensure_tile_filled(512, 256, [245, 250, 255, 255]);
        layer.pixels.set_pixel(512, 256, [90, 10, 77, 1]);
        layer.pixels.set_pixel(2, 1, [50, 60, 77, 128]);
        layer.pixels.set_pixel(1, 1, [3, 7, 11, 0]);
        layer.pixels.set_pixel(345, 1, [3, 7, 11, 0]);
        let original = layer.pixels.clone();
        auto_levels(&mut layer);
        assert_eq!(layer.pixels.pixel(2, 1), [0, 255, 77, 128]);
        assert_eq!(layer.pixels.pixel(512, 256), [255, 0, 77, 1]);
        hue_saturation(&mut layer, 120., 1.);
        assert_eq!(layer.pixels.pixel(2, 1), [77, 0, 255, 128]);
        let curve = [0.1, 0.3, 0.8, 0.4, 0.2];
        let tone = |v: u8| (filters::tone_curve_value(curve, v as f32 / 255.) * 255.).round() as u8;
        apply_tone_curve(&mut layer, curve);
        assert_eq!(
            layer.pixels.pixel(2, 1),
            [tone(77), tone(0), tone(255), 128]
        );
        assert_eq!(layer.pixels.pixel(1, 1), [3, 7, 11, 0]);
        assert_eq!(original.pixel(2, 1), [50, 60, 77, 128]);
        assert_eq!(layer.pixels.tile_keys(), original.tile_keys());
        assert!(Arc::ptr_eq(
            &original.tiles[&(1, 0)],
            &layer.pixels.tiles[&(1, 0)]
        ));
        assert_eq!(
            &layer.pixels.tile_data(2, 1).unwrap()[4..8],
            &[245, 250, 255, 255]
        );
    }

    #[test]
    fn lookup_tables_match_the_scalar_formulas_at_every_byte_value() {
        let mut original = Layer::new(1, "ramp", 256, 256);
        for x in 0..256 {
            original
                .pixels
                .set_pixel(x, 0, [x as u8, (255 - x) as u8, (x * 73) as u8, 128]);
        }
        let mut layer = original.clone();
        levels(&mut layer, 0.1, 0.9, 1.6, 0.05, 0.95);
        for x in 0..256 {
            let mut expected = original.pixels.pixel(x, 0);
            for c in &mut expected[..3] {
                let input = (*c as f32 / 255. - 0.1) / (0.9 - 0.1);
                let normalized = input.clamp(0., 1.).powf(1. / 1.6);
                *c = ((0.05 + normalized * (0.95 - 0.05)) * 255.).round() as u8;
            }
            assert_eq!(layer.pixels.pixel(x, 0), expected);
        }
        for (brightness, contrast, saturation, gamma) in [
            (0.13, 0.31, 1.35, 1.8),
            (0., 0., 1., 1.),
            (0.1, 0., 1., 1.),
            (-0.12, 0.14, 0., 0.62),
        ] {
            let mut layer = original.clone();
            color_adjust(&mut layer, brightness, contrast, saturation, gamma);
            for x in 0..256 {
                let [r, g, b, a] = original.pixels.pixel(x, 0);
                let rgb = [r, g, b].map(|c| {
                    let v = (c as f32 / 255.).powf(1. / gamma);
                    ((v - 0.5) * (1. + contrast) + 0.5 + brightness).clamp(0., 1.)
                });
                let l = rgb[0] * 0.2126 + rgb[1] * 0.7152 + rgb[2] * 0.0722;
                let [r, g, b] =
                    rgb.map(|v| ((l + (v - l) * saturation) * 255.).round().clamp(0., 255.) as u8);
                assert_eq!(layer.pixels.pixel(x, 0), [r, g, b, a]);
            }
        }
    }

    #[test]
    fn blur_crosses_tile_seams_without_visiting_or_allocating_blank_gaps() {
        let mut layer = Layer::new(1, "sparse", 4096, 4096);
        gaussian_blur(&mut layer, 4096, 4096, 3);
        assert!(!layer.pixels.has_allocated_tiles());
        let paint = [245, 100, 40, 255];
        layer.pixels.set_pixel(511, 511, paint);
        layer.pixels.set_pixel(3900, 3900, paint);
        let work: u32 = filter_regions(&layer.pixels, 3)
            .map(|[x, y, right, bottom]| (right - x) * (bottom - y))
            .sum();
        assert!(work <= 2 * (TILE_SIZE + 6).pow(2));
        let mut sharp = layer.clone();
        sharpen(&mut sharp, 4096, 4096, 0.5);
        assert_eq!(sharp.pixels.tile_keys(), layer.pixels.tile_keys());
        assert_eq!(sharp.pixels.pixel(511, 511), [255, 255, 120, 255]);
        gaussian_blur(&mut layer, 4096, 4096, 3);
        assert_eq!(
            layer.pixels.tile_keys(),
            [(1, 1), (1, 2), (2, 1), (2, 2), (15, 15)]
        );
        assert!(layer.pixels.pixel(512, 512)[3] > 0);
        for y in 0..9 {
            for x in 0..9 {
                assert_eq!(
                    layer.pixels.pixel(507 + x, 507 + y),
                    layer.pixels.pixel(3896 + x, 3896 + y)
                );
            }
        }
    }
}

#[cfg(test)]
mod composite_regression_tests {
    use super::*;

    #[test]
    fn flattening_separate_clipping_runs_preserves_the_displayed_picture() {
        let mut doc = Document::new(1, 1);
        doc.layers.clear();
        for (index, (pixel, clipping)) in [
            ([0, 0, 0, 128], false),
            ([0, 0, 0, 255], true),
            ([0, 0, 0, 128], false),
            ([255, 0, 0, 255], true),
        ]
        .into_iter()
        .enumerate()
        {
            let mut layer = Layer::new(index as u64 + 1, "layer", 1, 1);
            layer.clipping = clipping;
            layer.pixels.set_pixel(0, 0, pixel);
            doc.layers.push(layer);
        }
        let displayed = composite(&doc);
        let mut flattened = Document::new(1, 1);
        flattened.layers[0].pixels = TilePixels::from_dense(1, 1, &composite_transparent(&doc));
        let merged = composite(&flattened);
        for (before, after) in displayed.iter().zip(&merged) {
            assert!(
                before.abs_diff(*after) <= 1,
                "before={displayed:?}, after={merged:?}"
            );
        }
    }

    #[test]
    fn sampling_a_linear_blend_layer_matches_the_displayed_picture() {
        let mut doc = Document::new(1, 1);
        doc.layers[0].linear_blend = true;
        doc.layers[0].pixels.set_pixel(0, 0, [0, 0, 0, 128]);
        assert_eq!(
            sample_composite_pixel(&doc, 0, 0).as_slice(),
            composite(&doc)
        );
    }
}

#[cfg(test)]
mod sampling_consistency_tests {
    use super::*;

    #[test]
    fn sampling_matches_display_for_every_blend_mode_with_opacity_and_masks() {
        for mode in [
            BlendMode::Normal,
            BlendMode::Multiply,
            BlendMode::Screen,
            BlendMode::Overlay,
            BlendMode::Darken,
            BlendMode::Lighten,
            BlendMode::ColorDodge,
            BlendMode::ColorBurn,
            BlendMode::HardLight,
            BlendMode::SoftLight,
            BlendMode::Difference,
            BlendMode::Exclusion,
            BlendMode::Add,
            BlendMode::Subtract,
        ] {
            for linear in [false, true] {
                for masked in [false, true] {
                    for opacity in [0.0, 0.7, 1.0] {
                        let mut doc = Document::new(2, 1);
                        doc.layers[0].pixels.set_pixel(0, 0, [30, 90, 160, 190]);
                        doc.layers[0].pixels.set_pixel(1, 0, [230, 170, 100, 80]);
                        let mut layer = Layer::new(2, "blend", 2, 1);
                        layer.pixels.set_pixel(0, 0, [210, 130, 70, 160]);
                        layer.pixels.set_pixel(1, 0, [60, 140, 200, 220]);
                        layer.blend = mode;
                        layer.linear_blend = linear;
                        layer.opacity = opacity;
                        if masked {
                            let mut mask = TilePixels::new(2, 1);
                            mask.set_mask_pixel(0, 0, [100; 4]);
                            layer.mask = Some(mask);
                        }
                        doc.layers.push(layer);
                        let displayed = composite(&doc);
                        let sampler = CompositeSampler::new(&doc);
                        for x in 0..2 {
                            assert_eq!(
                                sampler.sample(&doc, x, 0).as_slice(),
                                &displayed[x as usize * 4..x as usize * 4 + 4],
                                "mode={mode:?}, linear={linear}, masked={masked}, opacity={opacity}, x={x}"
                            );
                            assert_eq!(
                                sampler.sample_below(&doc, doc.layers.len(), x, 0),
                                sampler.sample(&doc, x, 0)
                            );
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod guide_history_tests {
    use super::*;

    #[test]
    fn undo_and_redo_restore_saved_state_tokens() {
        let mut doc = Document::new(8, 8);
        let mut history = History::default();
        let initial = history.state_token();
        history.insert_layer(&mut doc.layers, 1, Layer::new(2, "saved", 8, 8));
        let saved = history.state_token();
        history.mark_saved(saved);
        history.insert_layer(&mut doc.layers, 2, Layer::new(3, "later", 8, 8));
        let later = history.state_token();
        assert!(history.is_dirty());
        history.undo_document(&mut doc);
        assert_eq!(history.state_token(), saved);
        assert!(!history.is_dirty());
        history.undo_document(&mut doc);
        assert_eq!(history.state_token(), initial);
        assert!(history.is_dirty());
        history.redo_document(&mut doc);
        assert_eq!(history.state_token(), saved);
        assert!(!history.is_dirty());
        history.redo_document(&mut doc);
        assert_eq!(history.state_token(), later);
        assert!(history.is_dirty());
        history.undo_document(&mut doc);
        assert_eq!(history.state_token(), saved);
        assert!(!history.is_dirty());
    }

    #[test]
    fn history_size_counts_payloads_without_depending_on_postcard_encoding() {
        let mut layer = Layer::new(1, "layer", 512, 256);
        layer.pixels.fill_shared([7, 22, 133, 255]);
        layer.mask = Some(layer.pixels.clone());
        let insert = History::entry_size(&HistoryEntry::Insert {
            index: 0,
            layer: layer.clone(),
        });
        // Variable-length IDs and indices change the serialized length only.
        layer.id = u64::MAX;
        let delete = History::entry_size(&HistoryEntry::Delete {
            index: usize::MAX,
            layer: layer.clone(),
        });
        assert_eq!(insert, delete);
        assert!(insert >= 4 * TILE_BYTES);
        let overhead = size_of::<HistoryEntry>();
        let mask = HistoryEntry::Mask {
            id: layer.id,
            before: layer.mask.clone(),
            after: layer.mask.clone(),
        };
        assert_eq!(History::entry_size(&mask) + layer.name.len(), insert);

        let stroke = VectorStroke {
            points: vec![
                VectorPoint {
                    x: 1.,
                    y: 2.,
                    width: 3.
                };
                13
            ],
            anchors: vec![VectorAnchor {
                x: 1.,
                y: 2.,
                width: 3.,
                in_x: 0.,
                in_y: 0.,
                out_x: 1.,
                out_y: 0.,
                corner: false,
            }],
            color: [42; 4],
            hardness: 1.,
        };
        let vectors =
            size_of::<VectorStroke>() + 13 * size_of::<VectorPoint>() + size_of::<VectorAnchor>();
        layer.vector = Some(vec![stroke]);
        let vector = HistoryEntry::Vector {
            id: 3,
            start: 0,
            before: None,
            after: layer.vector.clone(),
        };
        assert_eq!(History::entry_size(&vector), overhead + vectors);

        let doc = Document::new(512, 256);
        let state = HistoryEntry::DocumentState {
            width: doc.width,
            height: doc.height,
            dpi: doc.dpi,
            layers: vec![layer],
            guide: GuideImage::fit_to_canvas(2, 1, vec![128; 8], &doc),
        };
        assert_eq!(
            History::entry_size(&state),
            insert + size_of::<Layer>() + vectors + 8
        );
        let metadata = HistoryEntry::Metadata {
            key: "key".into(),
            before: Some("old".into()),
            after: Some("new".into()),
        };
        assert_eq!(History::entry_size(&metadata), overhead + 9);
    }

    #[test]
    fn history_accounts_for_the_cached_size_of_each_inverse_snapshot() {
        let mut doc = Document::new(256, 256);
        let mut history = History::default();
        history.begin();
        history.record_tile(&doc.layers[0], 0, 0);
        doc.layers[0].pixels.set_pixel(0, 0, [127; 4]);
        history.commit();
        let absent = history.undo[0].size_bytes;
        assert_eq!(history.undo_bytes, absent);
        assert!(absent < TILE_BYTES);
        for _ in 0..2 {
            history.undo_document(&mut doc);
            assert_eq!(history.undo_bytes, 0);
            assert_eq!(history.redo_bytes, history.redo[0].size_bytes);
            assert_eq!(history.redo_bytes, absent + TILE_BYTES);
            history.redo_document(&mut doc);
            assert_eq!(history.redo_bytes, 0);
            assert_eq!(history.undo_bytes, absent);
        }
    }

    #[test]
    fn unreadable_undo_spill_does_not_skip_an_entry_or_change_saved_state() {
        let mut doc = Document::new(8, 8);
        let mut history = History::default();
        history.set_next_label("Saved");
        history.insert_layer(&mut doc.layers, 1, Layer::new(2, "saved", 8, 8));
        let saved = history.state_token();
        history.mark_saved(saved);
        history.set_next_label("Later");
        history.insert_layer(&mut doc.layers, 2, Layer::new(3, "later", 8, 8));
        for entry in history.undo.drain(..) {
            history
                .undo_spills
                .push(History::spill_path(&entry).unwrap());
        }
        history.undo_bytes = 0;
        let newest = history.undo_spills.last().unwrap().clone();
        let valid = std::fs::read(&newest).unwrap();
        std::fs::write(&newest, b"corrupted history").unwrap();
        let token = history.state_token();
        for _ in 0..2 {
            history.undo_document(&mut doc);
            assert_eq!(history.undo_labels(), ["Saved", "Later"]);
            assert!(history.redo_labels().is_empty());
            assert_eq!(doc.layers.len(), 3);
            assert_eq!(history.state_token(), token);
            assert!(history.is_dirty());
            assert_eq!(history.undo_spills.len(), 2);
            assert!(newest.exists());
            assert!(history.take_error().is_some());
        }
        std::fs::write(&newest, valid).unwrap();
        history.undo_document(&mut doc);
        assert_eq!(doc.layers.len(), 2);
        assert_eq!(history.state_token(), saved);
        assert!(!history.is_dirty());
        assert!(history.take_error().is_none());
        assert_eq!(history.redo_labels(), ["Later"]);
        history.redo_document(&mut doc);
        assert_eq!(history.undo_labels(), ["Saved", "Later"]);
        assert_eq!(doc.layers.len(), 3);
        assert_eq!(history.state_token(), token);
    }

    #[test]
    fn missing_redo_spill_can_be_retried_without_skipping_history() {
        let mut doc = Document::new(8, 8);
        let mut history = History::default();
        history.insert_layer(&mut doc.layers, 1, Layer::new(2, "later", 8, 8));
        let later = history.state_token();
        history.undo_document(&mut doc);
        let token = history.state_token();
        let entry = history.redo.pop().unwrap();
        let path = History::spill_path(&entry).unwrap();
        let valid = std::fs::read(&path).unwrap();
        history.redo_spills.push(path.clone());
        history.redo_bytes = 0;
        std::fs::remove_file(&path).unwrap();
        for _ in 0..2 {
            history.redo_document(&mut doc);
            assert_eq!(doc.layers.len(), 1);
            assert_eq!(history.state_token(), token);
            assert_eq!(history.redo_spills.len(), 1);
            assert!(history.can_redo());
            assert!(history.take_error().is_some());
        }
        std::fs::write(&path, valid).unwrap();
        history.redo_document(&mut doc);
        assert_eq!(doc.layers.len(), 2);
        assert_eq!(history.state_token(), later);
        assert!(history.take_error().is_none());
    }

    #[test]
    fn guide_drag_is_one_undo_step_and_does_not_advance_artwork_revision() {
        let mut doc = Document::new(16, 16);
        let mut history = History::default();
        let guide = GuideImage::fit_to_canvas(2, 2, [255, 0, 255, 255].repeat(4), &doc).unwrap();
        history.set_guide(&mut doc, Some(guide));
        let revision = history.content_revision();
        let opacity_before = doc.guide.as_ref().unwrap().opacity;
        history.begin();
        for opacity in [0.6, 0.7, 0.8] {
            let mut changed = doc.guide.clone().unwrap();
            changed.opacity = opacity;
            history.set_guide(&mut doc, Some(changed));
        }
        history.commit();
        assert_eq!(history.content_revision(), revision);
        history.undo_document(&mut doc);
        assert_eq!(doc.guide.as_ref().unwrap().opacity, opacity_before);
        assert_eq!(history.content_revision(), revision);
        history.redo_document(&mut doc);
        assert_eq!(doc.guide.as_ref().unwrap().opacity, 0.8);
        history.undo_document(&mut doc);
        history.undo_document(&mut doc);
        assert!(doc.guide.is_none());
    }

    #[test]
    fn cancelled_transaction_restores_layers_and_redo() {
        let mut doc = Document::new(8, 8);
        let mut history = History::default();
        history.insert_layer(&mut doc.layers, 1, Layer::new(2, "prior", 8, 8));
        history.undo_document(&mut doc);
        assert!(history.can_redo());
        let state = history.state_token();
        history.begin();
        history.insert_layer(&mut doc.layers, 1, Layer::new(3, "temporary", 8, 8));
        history.cancel(&mut doc);
        assert_eq!(doc.layers.len(), 1);
        assert_eq!(history.state_token(), state);
        assert!(history.can_redo());
    }

    #[test]
    fn canvas_resize_moves_the_guide_with_artwork_and_undo_restores_it() {
        let mut doc = Document::new(16, 16);
        doc.guide = GuideImage::fit_to_canvas(8, 8, [255, 0, 255, 255].repeat(64), &doc);
        let before = doc.guide.as_ref().unwrap().clone();
        let mut history = History::default();
        history.resize_document(&mut doc, 20, 18, 300.0).unwrap();
        assert_eq!(doc.guide.as_ref().unwrap().offset_x, before.offset_x + 2.0);
        assert_eq!(doc.guide.as_ref().unwrap().offset_y, before.offset_y + 1.0);
        history.undo_document(&mut doc);
        assert!(doc.guide.as_ref().unwrap() == &before);
    }
}

#[cfg(test)]
mod vector_resize_tests {
    use super::*;

    fn vector_document() -> Document {
        let mut doc = Document::new(16, 16);
        doc.layers[0].pixels.set_pixel(6, 7, [80, 40, 20, 255]);
        let mut layer = Layer::new(2, "Vector", 16, 16);
        layer.vector = Some(vec![VectorStroke::fitted(
            vec![
                VectorPoint {
                    x: 3.5,
                    y: 6.5,
                    width: 2.0,
                },
                VectorPoint {
                    x: 12.5,
                    y: 8.5,
                    width: 3.0,
                },
            ],
            [10, 20, 30, 200],
            0.8,
        )]);
        vector::render_all(&mut layer, 16, 16, None);
        doc.layers.push(layer);
        doc
    }

    #[test]
    fn canvas_resize_keeps_vector_geometry_aligned_with_pixels() {
        for (width, height, dx, dy) in [(21, 23, 2.0, 3.0), (11, 9, -2.0, -3.0)] {
            let mut doc = vector_document();
            let before = doc.layers[1].vector.as_ref().unwrap()[0].clone();
            let mut history = History::default();
            history
                .resize_document(&mut doc, width, height, 300.0)
                .unwrap();
            let after = &doc.layers[1].vector.as_ref().unwrap()[0];
            assert_eq!(after.points.len(), before.points.len());
            assert_eq!(after.anchors.len(), before.anchors.len());
            for (old, new) in before.points.iter().zip(&after.points) {
                assert_eq!((new.x, new.y), (old.x + dx, old.y + dy));
                assert_eq!(new.width, old.width);
            }
            for (old, new) in before.anchors.iter().zip(&after.anchors) {
                assert_eq!((new.x, new.y), (old.x + dx, old.y + dy));
                assert_eq!((new.in_x, new.in_y), (old.in_x, old.in_y));
                assert_eq!((new.out_x, new.out_y), (old.out_x, old.out_y));
                assert_eq!(new.width, old.width);
                assert_eq!(new.corner, old.corner);
            }
            assert_eq!(after.color, before.color);
            assert_eq!(after.hardness, before.hardness);
            assert_eq!(
                doc.layers[0]
                    .pixels
                    .pixel((6.0 + dx) as u32, (7.0 + dy) as u32),
                [80, 40, 20, 255]
            );
            // Editing a curve redraws its pixels. That redraw must not make
            // the resized line jump back to its old canvas coordinates.
            let cached = doc.layers[1].pixels.to_dense();
            vector::render_all(&mut doc.layers[1], width, height, None);
            assert_eq!(doc.layers[1].pixels.to_dense(), cached);
        }
    }

    #[test]
    fn canvas_resize_undo_redo_restores_vector_geometry_and_pixels() {
        for (width, height) in [(20, 22), (11, 9)] {
            let mut doc = vector_document();
            let before = doc.clone();
            let mut history = History::default();
            history.begin();
            history
                .resize_document(&mut doc, width, height, 600.0)
                .unwrap();
            history.commit();
            let after = doc.clone();
            for _ in 0..2 {
                history.undo_document(&mut doc);
                assert_eq!((doc.width, doc.height, doc.dpi), (16, 16, before.dpi));
                assert_eq!(doc.layers[1].vector, before.layers[1].vector);
                assert_eq!(
                    doc.layers[1].pixels.to_dense(),
                    before.layers[1].pixels.to_dense()
                );
                history.redo_document(&mut doc);
                assert_eq!((doc.width, doc.height, doc.dpi), (width, height, 600.0));
                assert_eq!(doc.layers[1].vector, after.layers[1].vector);
                assert_eq!(
                    doc.layers[1].pixels.to_dense(),
                    after.layers[1].pixels.to_dense()
                );
            }
        }
    }

    #[test]
    fn canvas_resize_preserves_point_only_strokes_outside_the_cropped_canvas() {
        let mut doc = Document::new(16, 16);
        doc.layers[0].vector = Some(vec![VectorStroke {
            points: vec![
                VectorPoint {
                    x: 1.5,
                    y: 4.5,
                    width: 2.0,
                },
                VectorPoint {
                    x: 10.5,
                    y: 7.5,
                    width: 2.0,
                },
            ],
            color: [10, 20, 30, 255],
            hardness: 1.0,
            anchors: Vec::new(),
        }]);
        vector::render_all(&mut doc.layers[0], 16, 16, None);
        let mut history = History::default();
        history.resize_document(&mut doc, 11, 9, 300.0).unwrap();
        let stroke = &doc.layers[0].vector.as_ref().unwrap()[0];
        assert_eq!(stroke.points.len(), 2);
        assert_eq!(
            stroke.points[0],
            VectorPoint {
                x: -0.5,
                y: 1.5,
                width: 2.0
            }
        );
        assert_eq!(
            stroke.points[1],
            VectorPoint {
                x: 8.5,
                y: 4.5,
                width: 2.0
            }
        );
        assert!(stroke.anchors.is_empty());
        let cached = doc.layers[0].pixels.to_dense();
        vector::render_all(&mut doc.layers[0], 11, 9, None);
        assert_eq!(doc.layers[0].pixels.to_dense(), cached);
    }

    #[test]
    fn canvas_resize_preserves_curved_stroke_handles() {
        let mut doc = Document::new(16, 16);
        let mut expected = VectorStroke::fitted(
            vec![
                VectorPoint {
                    x: 3.5,
                    y: 5.5,
                    width: 2.0,
                },
                VectorPoint {
                    x: 7.5,
                    y: 10.5,
                    width: 2.5,
                },
                VectorPoint {
                    x: 12.5,
                    y: 4.5,
                    width: 3.0,
                },
            ],
            [10, 20, 30, 200],
            0.8,
        );
        assert!(expected.points.iter().any(|point| point.y > 8.0));
        doc.layers[0].vector = Some(vec![expected.clone()]);
        vector::render_all(&mut doc.layers[0], 16, 16, None);
        History::default()
            .resize_document(&mut doc, 20, 22, 300.0)
            .unwrap();
        for point in &mut expected.points {
            point.x += 2.0;
            point.y += 3.0;
        }
        for anchor in &mut expected.anchors {
            anchor.x += 2.0;
            anchor.y += 3.0;
        }
        assert_eq!(doc.layers[0].vector, Some(vec![expected]));
    }

    #[test]
    fn dpi_only_resize_does_not_change_vector_geometry() {
        let mut doc = vector_document();
        let before = doc.clone();
        let mut history = History::default();
        assert!(history.resize_document(&mut doc, 16, 16, 600.0).unwrap());
        assert_eq!(doc.layers[1].vector, before.layers[1].vector);
        assert_eq!(
            doc.layers[1].pixels.to_dense(),
            before.layers[1].pixels.to_dense()
        );
        let token = history.state_token();
        assert!(!history.resize_document(&mut doc, 16, 16, 600.0).unwrap());
        assert_eq!(history.state_token(), token);
        // Integer centering also produces zero offsets for a one-pixel change.
        assert!(history.resize_document(&mut doc, 17, 15, 600.0).unwrap());
        assert_eq!(doc.layers[1].vector, before.layers[1].vector);
    }
}

#[cfg(test)]
mod tile_tests {
    use super::*;

    #[test]
    fn tiles_changed_since_reports_only_written_tiles() {
        let mut pixels = TilePixels::new(600, 600);
        pixels.set_pixel(10, 10, [1, 2, 3, 255]);
        pixels.set_pixel(300, 10, [1, 2, 3, 255]);
        let before = pixels.clone();
        pixels.set_pixel(310, 20, [9, 9, 9, 255]);
        pixels.set_pixel(10, 300, [9, 9, 9, 255]);
        let mut changed = pixels.tiles_changed_since(&before);
        changed.sort_unstable();
        assert_eq!(changed, vec![(0, 1), (1, 0)]);
        assert!(before.tiles_changed_since(&before).is_empty());
    }
}

#[cfg(test)]
mod tone_composite_tests {
    use super::*;

    #[test]
    fn tone_layers_composite_the_same_whole_or_by_tile() {
        let mut doc = Document::new(600, 400);
        doc.dpi = 600.0;
        for y in 0..400 {
            for x in 0..600 {
                doc.layers[0].pixels.set_pixel(x, y, [0, 0, 0, 100]);
            }
        }
        doc.layers[0].tone = Some(ToneSettings::default());
        let whole = composite(&doc);
        // Neither flat grey nor white: dots.
        let values: std::collections::HashSet<u8> = whole.chunks_exact(4).map(|p| p[0]).collect();
        assert!(values.contains(&255) && values.contains(&0), "no halftone");
        let (w, h, tile) = composite_tile(&doc, 1, 1).unwrap();
        for y in 0..h {
            for x in 0..w {
                let (dx, dy) = (TILE_SIZE + x, TILE_SIZE + y);
                let a = &whole[((dy * 600 + dx) * 4) as usize..][..4];
                let b = &tile[((y * w + x) * 4) as usize..][..4];
                assert_eq!(a, b, "at {dx},{dy}");
            }
        }
        assert_eq!(
            sample_composite_pixel(&doc, 300, 200),
            [
                whole[(200 * 600 + 300) * 4],
                whole[(200 * 600 + 300) * 4 + 1],
                whole[(200 * 600 + 300) * 4 + 2],
                255
            ]
        );
    }
}

/// Bake each raster layer’s halftone and tint into its pixels for PSD exchange.
pub fn bake_display_layers(doc: &Document) -> Document {
    let mut baked = doc.clone();
    for (source, layer) in doc.layers.iter().zip(&mut baked.layers) {
        if source.kind != LayerKind::Raster
            || (source.tone.is_none() && source.layer_color.is_none())
        {
            continue;
        }
        for ((x, y), tile) in source.pixels.tiles() {
            let pixels = display_tile(source, doc.dpi, x, y, (0, 0), tile);
            layer
                .pixels
                .tiles
                .insert((x, y), Arc::new(pixels.into_owned()));
        }
        layer.tone = None;
        layer.layer_color = None;
    }
    baked
}

#[cfg(test)]
mod accuracy_tests {
    use super::*;

    #[test]
    fn dodge_and_burn_preserve_black_and_white_backdrop_boundaries() {
        // The singular pairs follow the backdrop-first cases in W3C
        // Compositing and Blending Level 1, sections 10.1.7 and 10.1.8.
        // https://www.w3.org/TR/compositing-1/#blendingcolordodge
        assert_eq!(blend_channel(BlendMode::ColorDodge, 1.0, 0.0), 0.0);
        assert_eq!(blend_channel(BlendMode::ColorBurn, 0.0, 1.0), 1.0);
        assert_eq!(blend_channel(BlendMode::ColorDodge, 0.5, 0.25), 0.5);
        assert_eq!(blend_channel(BlendMode::ColorBurn, 0.5, 0.75), 0.5);
        for (blend, destination, source) in [
            (BlendMode::ColorDodge, [0, 0, 0, 255], [255; 4]),
            (BlendMode::ColorBurn, [255; 4], [0, 0, 0, 255]),
        ] {
            for linear in [false, true] {
                for opacity in [0.5, 1.0] {
                    let mut doc = Document::new(1, 1);
                    doc.layers[0].pixels.set_pixel(0, 0, destination);
                    let mut top = Layer::new(2, "blend", 1, 1);
                    top.blend = blend;
                    top.linear_blend = linear;
                    top.opacity = opacity;
                    top.pixels.set_pixel(0, 0, source);
                    doc.layers.push(top);
                    assert_eq!(composite(&doc), destination);
                    assert_eq!(composite_transparent(&doc), destination);
                    assert_eq!(sample_composite_pixel(&doc, 0, 0), destination);
                }
            }
        }
    }

    #[test]
    fn strided_halving_keeps_padding_out_and_marks_only_the_updated_area() {
        let mut pixels = vec![255u8; 11 * 5 * 4];
        for y in 0..5 {
            for x in 0..7 {
                let offset = (11 * y + x) * 4;
                let v = (y * 40 + x * 5) as u8;
                pixels[offset..offset + 4].copy_from_slice(&[v, 255 - v, 9, v]);
            }
        }
        let mut out = vec![81; 8 * 6 * 4];
        let dirty = downsample_half_strided(&pixels, 11, (7, 5), (4, 2), &mut out, (8, 6));
        assert_eq!(dirty, Some([2, 1, 6, 4]));
        for (i, rgba) in out.as_chunks::<4>().0.iter().enumerate() {
            let (x, y) = (i % 8, i / 8);
            if (2..6).contains(&x) && (1..4).contains(&y) {
                let value = ((y - 1) * 80 + (x - 2) * 10) as u8;
                assert_eq!(rgba[2], 9);
                assert_eq!(
                    rgba[3],
                    value + if y == 3 { 0 } else { 20 } + if x == 5 { 0 } else { 3 }
                );
            } else {
                assert_eq!(rgba, &[81; 4]);
            }
        }
        assert_eq!(
            downsample_half_strided(&[], 0, (0, 0), (0, 0), &mut out, (8, 6)),
            None
        );
    }

    #[test]
    fn all_uniform_channels_survive_halving_with_alpha() {
        for v in 0..=255u8 {
            let pixel = [v, 255 - v, v.rotate_left(2), v];
            let mut output = [0; 4];
            downsample_half_into(&pixel.repeat(4), 2, 2, 0, 0, &mut output, 1, 1);
            assert_eq!(output, pixel);
        }
    }

    #[test]
    fn halving_keeps_flat_colours_and_averages_in_linear_light() {
        // A flat colour stays exactly the same at every level.
        let flat = [123u8, 45, 200, 255].repeat(16);
        let mut half = vec![0u8; 4 * 4];
        downsample_half_into(&flat, 4, 4, 0, 0, &mut half, 2, 2);
        assert_eq!(half, [123u8, 45, 200, 255].repeat(4));
        // Black and white stripes: half the light, not mid-grey paint.
        let mut stripes = Vec::new();
        for _ in 0..2 {
            stripes.extend([0, 0, 0, 255, 255, 255, 255, 255]);
        }
        let mut one = vec![0u8; 4];
        downsample_half_into(&stripes, 2, 2, 0, 0, &mut one, 1, 1);
        assert!((186..=189).contains(&one[0]), "{}", one[0]);
    }

    /// A 256×4 layer holding every 8-bit value in each channel.
    fn ramp(alpha: u8) -> Document {
        let mut doc = Document::new(256, 4);
        for x in 0..256u32 {
            let v = x as u8;
            doc.layers[0].pixels.set_pixel(x, 0, [v, 0, 0, alpha]);
            doc.layers[0].pixels.set_pixel(x, 1, [0, v, 0, alpha]);
            doc.layers[0].pixels.set_pixel(x, 2, [0, 0, v, alpha]);
            doc.layers[0]
                .pixels
                .set_pixel(x, 3, [v, 255 - v, v / 2, alpha]);
        }
        doc
    }

    #[test]
    fn opaque_pixels_composite_to_exactly_themselves() {
        let doc = ramp(255);
        let whole = composite(&doc);
        let (_, _, tile) = composite_tile(&doc, 0, 0).unwrap();
        for y in 0..4u32 {
            for x in 0..256u32 {
                let expected = doc.layers[0].pixels.pixel(x, y);
                let i = ((y * 256 + x) * 4) as usize;
                assert_eq!(&whole[i..i + 4], &expected, "whole at {x},{y}");
                assert_eq!(&tile[i..i + 4], &expected, "tile at {x},{y}");
            }
        }
    }

    #[test]
    fn translucent_pixels_round_to_nearest() {
        let doc = ramp(128);
        let out = composite(&doc);
        for x in 0..256u32 {
            let a = 128.0 / 255.0;
            let expected = (x as f32 / 255.0 * a + (1.0 - a)) * 255.0;
            let got = out[(x * 4) as usize] as f32;
            assert!(
                (got - expected).abs() <= 0.5 + 1e-3,
                "{x}: {got} vs {expected}"
            );
        }
    }

    #[test]
    fn neutral_filters_leave_colours_unchanged() {
        let doc = ramp(255);
        let mut layer = doc.layers[0].clone();
        hue_saturation(&mut layer, 0.0, 1.0);
        let mut adjusted = doc.layers[0].clone();
        color_adjust(&mut adjusted, 0.0, 0.0, 1.0, 1.0);
        for y in 0..4 {
            for x in 0..256 {
                let original = doc.layers[0].pixels.pixel(x, y);
                assert_eq!(layer.pixels.pixel(x, y), original, "hue at {x},{y}");
                assert_eq!(adjusted.pixels.pixel(x, y), original, "adjust at {x},{y}");
            }
        }
    }

    #[test]
    fn auto_levels_preserves_constant_channels_and_transparent_pixels() {
        let mut layer = Layer::new(1, "flat colour", 3, 1);
        layer.pixels.set_pixel(0, 0, [120, 80, 200, 128]);
        layer.pixels.set_pixel(1, 0, [180, 80, 200, 255]);
        layer.pixels.set_pixel(2, 0, [10, 20, 30, 0]);
        auto_levels(&mut layer);
        assert_eq!(layer.pixels.pixel(0, 0), [0, 80, 200, 128]);
        assert_eq!(layer.pixels.pixel(1, 0), [255, 80, 200, 255]);
        assert_eq!(layer.pixels.pixel(2, 0), [10, 20, 30, 0]);

        let mut flat = Layer::new(2, "single colour", 1, 1);
        flat.pixels.set_pixel(0, 0, [120, 80, 200, 255]);
        auto_levels(&mut flat);
        assert_eq!(flat.pixels.pixel(0, 0), [120, 80, 200, 255]);
    }
}

#[cfg(test)]
mod layer_tree_tests {
    use super::*;

    fn layer(id: u64, parent: Option<u64>, folder: bool) -> Layer {
        let mut layer = Layer::new(id, format!("{id}"), 8, 8);
        layer.parent_id = parent;
        if folder {
            layer.kind = LayerKind::Folder;
        }
        layer
    }

    fn ids(layers: &[Layer]) -> Vec<u64> {
        layers.iter().map(|layer| layer.id).collect()
    }

    #[test]
    fn folder_contents_sit_directly_below_the_folder() {
        // 3 is a child of folder 2 but was added on top of everything.
        let layers = vec![
            layer(1, None, false),
            layer(2, None, true),
            layer(4, None, false),
            layer(3, Some(2), false),
        ];
        assert_eq!(layer_tree_order(&layers), vec![1, 3, 2, 4]);
        // Nested folders and a missing parent.
        let layers = vec![
            layer(5, Some(6), false),
            layer(1, Some(99), false),
            layer(6, Some(2), true),
            layer(2, None, true),
            layer(7, Some(2), false),
        ];
        assert_eq!(layer_tree_order(&layers), vec![1, 5, 6, 7, 2]);
    }

    #[test]
    fn ordered_folder_fast_path_agrees_with_full_ordering() {
        let mut stack = vec![
            layer(1, Some(3), false),
            layer(2, Some(3), false),
            layer(3, Some(4), true),
            layer(4, None, true),
            layer(5, None, false),
        ];
        assert!(layers_already_ordered(&stack));
        stack.swap(1, 4);
        assert!(!layers_already_ordered(&stack));
        // Exercise every parent assignment in a small forest. Invalid links
        // and loops must fall back to the full ordering logic.
        for mut code in 0..6_u32.pow(5) {
            for l in &mut stack {
                l.kind = LayerKind::Folder;
                let parent = code % 6;
                l.parent_id = (parent != 0).then_some(u64::from(parent));
                code /= 6;
            }
            if layers_already_ordered(&stack) {
                assert_eq!(ids(&stack), layer_tree_order(&stack));
            }
        }
        stack[0].parent_id = Some(100);
        assert!(!layers_already_ordered(&stack));
    }

    #[test]
    fn tidying_joins_the_last_undo_step() {
        let mut doc = Document::new(8, 8);
        doc.layers = vec![layer(1, None, false), layer(2, None, true)];
        let mut history = History::default();
        history.insert_layer(&mut doc.layers, 2, layer(3, Some(2), false));
        assert!(history.tidy_layer_tree(&mut doc.layers));
        assert_eq!(ids(&doc.layers), vec![1, 3, 2]);
        history.undo_document(&mut doc);
        assert_eq!(ids(&doc.layers), vec![1, 2]);
        history.redo_document(&mut doc);
        assert_eq!(ids(&doc.layers), vec![1, 3, 2]);
        assert!(!history.tidy_layer_tree(&mut doc.layers));
    }

    #[test]
    fn layer_set_focus_survives_spill_in_both_directions() {
        let mut doc = Document::new(8, 8);
        let mut history = History::default();
        history.begin();
        history.insert_layer(&mut doc.layers, 1, layer(2, None, false));
        history.insert_layer(&mut doc.layers, 2, layer(3, None, false));
        history.commit_layer_creation(1, false, 2);
        let entry = history.undo.pop().unwrap();
        history
            .undo_spills
            .push(History::spill_path(&entry).unwrap());
        history.undo_bytes = 0;
        history.undo_document(&mut doc);
        assert_eq!(history.take_layer_focus(None), Some((1, false)));
        let entry = history.redo.pop().unwrap();
        history
            .redo_spills
            .push(History::spill_path(&entry).unwrap());
        history.redo_bytes = 0;
        history.redo_document(&mut doc);
        assert_eq!(history.take_layer_focus(Some(1)), Some((2, false)));
        assert_eq!(history.take_layer_focus(Some(1)), None);
        assert_eq!(ids(&doc.layers), [1, 2, 3]);
    }

    #[test]
    fn tidying_joins_the_last_undo_step_when_it_was_spilled_to_disk() {
        let mut doc = Document::new(8, 8);
        doc.layers = vec![layer(1, None, false), layer(2, None, true)];
        let mut history = History::default();
        let initial = history.state_token();
        history.insert_layer(&mut doc.layers, 2, layer(3, Some(2), false));
        let inserted = history.state_token();
        let entry = history.undo.pop().unwrap();
        history
            .undo_spills
            .push(History::spill_path(&entry).unwrap());
        history.undo_bytes = 0;
        assert!(history.tidy_layer_tree(&mut doc.layers));
        assert_eq!(ids(&doc.layers), vec![1, 3, 2]);
        assert_eq!(history.state_token(), inserted);
        history.undo_document(&mut doc);
        assert_eq!(ids(&doc.layers), vec![1, 2]);
        assert_eq!(history.state_token(), initial);
        history.redo_document(&mut doc);
        assert_eq!(ids(&doc.layers), vec![1, 3, 2]);
        assert_eq!(history.state_token(), inserted);
    }

    #[test]
    fn tidying_preserves_layers_when_the_last_undo_spill_is_unreadable() {
        let mut doc = Document::new(8, 8);
        doc.layers = vec![layer(1, None, false), layer(2, None, true)];
        let mut history = History::default();
        history.insert_layer(&mut doc.layers, 2, layer(3, Some(2), false));
        let entry = history.undo.pop().unwrap();
        let path = History::spill_path(&entry).unwrap();
        history.undo_spills.push(path.clone());
        history.undo_bytes = 0;
        let original = std::fs::read(&path).unwrap();
        std::fs::write(&path, b"corrupted history").unwrap();
        assert!(!history.tidy_layer_tree(&mut doc.layers));
        assert_eq!(ids(&doc.layers), vec![1, 2, 3]);
        assert!(history.take_error().is_some());
        assert!(path.exists());
        std::fs::write(path, original).unwrap();
        assert!(history.tidy_layer_tree(&mut doc.layers));
        history.undo_document(&mut doc);
        assert_eq!(ids(&doc.layers), vec![1, 2]);
    }

    #[test]
    fn dropping_a_layer_on_a_folder_puts_it_inside() {
        let mut doc = Document::new(8, 8);
        doc.layers = vec![
            layer(1, None, false),
            layer(3, Some(2), false),
            layer(2, None, true),
            layer(4, None, false),
        ];
        let mut history = History::default();
        assert!(history.place_layer(&mut doc.layers, 4, 2, LayerPlacement::Into));
        assert_eq!(ids(&doc.layers), vec![1, 3, 4, 2]);
        assert_eq!(doc.layers[2].parent_id, Some(2));
        // Out again, below the folder.
        assert!(history.place_layer(&mut doc.layers, 4, 2, LayerPlacement::Below));
        assert_eq!(ids(&doc.layers), vec![1, 4, 3, 2]);
        assert_eq!(doc.layers[1].parent_id, None);
        // The folder moves with its contents, and cannot go into itself.
        assert!(history.place_layer(&mut doc.layers, 2, 1, LayerPlacement::Below));
        assert_eq!(ids(&doc.layers), vec![3, 2, 1, 4]);
        assert!(!history.place_layer(&mut doc.layers, 2, 3, LayerPlacement::Above));
        history.undo_document(&mut doc);
        assert_eq!(ids(&doc.layers), vec![1, 4, 3, 2]);
        history.undo_document(&mut doc);
        assert_eq!(ids(&doc.layers), vec![1, 3, 4, 2]);
        assert_eq!(doc.layers[2].parent_id, Some(2));
        history.undo_document(&mut doc);
        assert_eq!(ids(&doc.layers), vec![1, 3, 2, 4]);
        assert_eq!(doc.layers[3].parent_id, None);
    }
}

#[cfg(test)]
mod selection_mask_regression_tests {
    use super::*;

    fn sparse_mask_layer(width: u32) -> Layer {
        let mut layer = Layer::new(1, "masked", width, 1);
        for x in 0..width {
            layer.pixels.set_pixel(x, 0, [180, 40, 20, 255]);
        }
        layer.mask = Some(TilePixels::new(width, 1));
        layer
    }

    fn mask_value(layer: &Layer, x: u32) -> u8 {
        layer
            .mask
            .as_ref()
            .unwrap()
            .pixel_or_tile_default(x, 0, [255; 4])[0]
    }

    #[test]
    fn invert_selection_preserves_soft_coverage_and_round_trips() {
        let original = vec![0, 1, 64, 128, 254, 255];
        let mut selection = Selection {
            mask: original.clone(),
            active: true,
        };
        selection.invert(6, 1);
        assert_eq!(selection.mask, vec![255, 254, 191, 127, 1, 0]);
        selection.invert(6, 1);
        assert_eq!(selection.mask, original);
        assert!(selection.active);
    }

    #[test]
    fn identity_transform_keeps_soft_selection_pixels_masks_and_history_unchanged() {
        let mut layer = sparse_mask_layer(4);
        let original = layer.pixels.to_dense();
        let mut selection = Selection {
            mask: vec![0, 64, 128, 255],
            active: true,
        };
        let original_selection = selection.mask.clone();
        let mut history = History::default();
        history.begin();
        transform_selection(&mut layer, &mut selection, 4, 1, 1., 1., 0., &mut history);
        history.commit();
        assert_eq!(layer.pixels.to_dense(), original);
        assert_eq!(selection.mask, original_selection);
        assert!(!layer.mask.as_ref().unwrap().has_allocated_tiles());
        assert!(!history.can_undo());
        assert!(!history.is_dirty());
    }

    fn assert_masked_move_matches_visible_source_over(
        colors: &[[u8; 4]],
        mask_values: &[u8],
        selected: &[u8],
        dx: i32,
    ) {
        let width = colors.len() as u32;
        let mut doc = Document::new(width, 1);
        let mut layer_mask = TilePixels::new(width, 1);
        layer_mask.ensure_tile_filled(0, 0, [255; 4]);
        for (x, (&color, &mask)) in colors.iter().zip(mask_values).enumerate() {
            doc.layers[0].pixels.set_pixel(x as u32, 0, color);
            layer_mask.set_pixel(x as u32, 0, [mask; 4]);
        }
        doc.layers[0].mask = Some(layer_mask);
        // Compute the visible premultiplied image independently of how Move
        // encodes its result as raw paint and a separate layer mask.
        let original = colors
            .iter()
            .zip(mask_values)
            .map(|(color, &mask)| {
                let alpha = f64::from(color[3]) / 255.0 * f64::from(mask) / 255.0;
                [
                    f64::from(color[0]) * alpha,
                    f64::from(color[1]) * alpha,
                    f64::from(color[2]) * alpha,
                    alpha,
                ]
            })
            .collect::<Vec<_>>();
        let mut expected = original
            .iter()
            .zip(selected)
            .map(|(color, &coverage)| {
                color.map(|value| value * (1.0 - f64::from(coverage) / 255.0))
            })
            .collect::<Vec<_>>();
        for (src, (&color, &coverage)) in original.iter().zip(selected).enumerate() {
            let dst = src as i32 + dx;
            if !(0..width as i32).contains(&dst) {
                continue;
            }
            let moved = color.map(|value| value * f64::from(coverage) / 255.0);
            let destination = &mut expected[dst as usize];
            for channel in 0..4 {
                destination[channel] = moved[channel] + destination[channel] * (1.0 - moved[3]);
            }
        }
        let mut selection = Selection {
            mask: selected.to_vec(),
            active: true,
        };
        translate_selection(&mut doc.layers[0], &mut selection, width, 1, dx, 0);
        let rendered = composite_transparent(&doc);
        for (x, (pixel, expected)) in rendered.chunks_exact(4).zip(expected).enumerate() {
            if expected[3] == 0.0 {
                assert_eq!(pixel, [0; 4], "hidden paint became visible at {x}, dx={dx}");
            } else {
                let expected_alpha = (expected[3] * 255.0).round() as i32;
                assert!(
                    (i32::from(pixel[3]) - expected_alpha).abs() <= 1,
                    "alpha at {x}, dx={dx}: {pixel:?}, expected {expected_alpha}"
                );
                for channel in 0..3 {
                    let expected_color = (expected[channel] / expected[3]).round() as i32;
                    assert!(
                        (i32::from(pixel[channel]) - expected_color).abs() <= 1,
                        "color at {x}, dx={dx}: {pixel:?}, expected {expected:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn masked_move_composites_visible_source_and_destination() {
        for (source_mask, destination_mask, coverage) in [
            (0, 255, 128),
            (0, 255, 255),
            (128, 0, 128),
            (128, 64, 128),
            (128, 128, 64),
            (255, 0, 128),
            (64, 255, 200),
            (0, 0, 128),
        ] {
            assert_masked_move_matches_visible_source_over(
                &[[255, 0, 0, 255], [0, 0, 255, 255]],
                &[source_mask, destination_mask],
                &[coverage, 0],
                1,
            );
        }
        assert_masked_move_matches_visible_source_over(
            &[[255, 0, 0, 64], [0, 0, 255, 180]],
            &[64, 128],
            &[200, 0],
            1,
        );
    }

    #[test]
    fn masked_move_composites_partial_overlap_and_clipped_sources() {
        for dx in [-1, 1, 3] {
            assert_masked_move_matches_visible_source_over(
                &[
                    [255, 0, 0, 255],
                    [0, 255, 0, 255],
                    [0, 0, 255, 255],
                    [180, 120, 30, 255],
                    [50, 90, 160, 255],
                ],
                &[0, 80, 128, 255, 0],
                &[0, 128, 200, 64, 0],
                dx,
            );
        }
    }

    #[test]
    fn masked_move_repartitions_coverage_after_rounding_raw_alpha() {
        for (alpha, coverage, mask, expected_raw_alpha, expected_mask) in [
            (1, 128, 128, 1, 64),
            (2, 128, 128, 1, 129),
            (2, 129, 254, 1, 255),
            (1, 64, 128, 0, 128),
        ] {
            let mut layer = Layer::new(1, "quantized mask", 2, 1);
            layer.pixels.set_pixel(0, 0, [255, 0, 0, alpha]);
            let mut layer_mask = TilePixels::new(2, 1);
            layer_mask.ensure_tile_filled(0, 0, [255; 4]);
            layer_mask.set_pixel(0, 0, [mask; 4]);
            layer.mask = Some(layer_mask);
            let mut selection = Selection {
                mask: vec![coverage, 0],
                active: true,
            };
            translate_selection(&mut layer, &mut selection, 2, 1, 1, 0);
            assert_eq!(layer.pixels.pixel(1, 0)[3], expected_raw_alpha);
            assert_eq!(
                mask_value(&layer, 1),
                expected_mask,
                "alpha={alpha}, coverage={coverage}, mask={mask}"
            );
        }
    }

    #[test]
    fn masked_move_without_selection_translates_paint_and_mask_together() {
        let mut layer = sparse_mask_layer(3);
        let layer_mask = layer.mask.as_mut().unwrap();
        layer_mask.ensure_tile_filled(0, 0, [255; 4]);
        layer_mask.set_pixel(0, 0, [0; 4]);
        layer_mask.set_pixel(1, 0, [128; 4]);
        let original = layer.pixels.clone();
        translate_selection(&mut layer, &mut Selection::default(), 3, 1, 1, 0);
        assert_eq!(layer.pixels.pixel(0, 0), [0; 4]);
        assert_eq!(mask_value(&layer, 0), 255);
        for x in 1..3 {
            assert_eq!(layer.pixels.pixel(x, 0), original.pixel(x - 1, 0));
        }
        assert_eq!(mask_value(&layer, 1), 0);
        assert_eq!(mask_value(&layer, 2), 128);
    }

    #[test]
    fn moving_selection_preserves_unselected_sparse_mask_pixels() {
        let mut layer = sparse_mask_layer(4);
        let mut selection = Selection {
            mask: vec![255, 0, 0, 0],
            active: true,
        };
        translate_selection(&mut layer, &mut selection, 4, 1, 1, 0);
        for x in 0..4 {
            assert_eq!(mask_value(&layer, x), 255, "mask at {x}");
        }
    }

    #[test]
    fn transforming_selection_preserves_unselected_sparse_mask_pixels() {
        let mut layer = sparse_mask_layer(4);
        let mut selection = Selection {
            mask: vec![255, 0, 0, 0],
            active: true,
        };
        let mut history = History::default();
        history.begin();
        transform_selection(&mut layer, &mut selection, 4, 1, -1., 1., 0., &mut history);
        history.commit();
        for x in 0..4 {
            assert_eq!(mask_value(&layer, x), 255, "mask at {x}");
        }
        history.undo(&mut layer);
        assert!(!layer.mask.as_ref().unwrap().has_allocated_tiles());
        history.redo(&mut layer);
        for x in 0..4 {
            assert_eq!(mask_value(&layer, x), 255);
        }
    }

    #[test]
    fn mesh_warp_preserves_sparse_white_mask_and_history() {
        let mut layer = sparse_mask_layer(4);
        let mut selection = Selection::default();
        let mut history = History::default();
        history.begin();
        mesh_warp(
            &mut layer,
            &mut selection,
            4,
            1,
            [(1., 0.); 4],
            &mut history,
        );
        history.commit();
        for x in 1..4 {
            assert_eq!(mask_value(&layer, x), 255, "mask at {x}");
            assert_eq!(layer.pixels.pixel(x, 0)[3], 255);
        }
        for _ in 0..2 {
            history.undo(&mut layer);
            assert!(!layer.mask.as_ref().unwrap().has_allocated_tiles());
            history.redo(&mut layer);
            for x in 1..4 {
                assert_eq!(mask_value(&layer, x), 255);
            }
        }
    }

    #[test]
    fn mesh_warp_interpolates_mask_coverage_without_alpha_weighting() {
        let mut layer = sparse_mask_layer(4);
        let mask = layer.mask.as_mut().unwrap();
        mask.ensure_tile_filled(0, 0, [255; 4]);
        mask.set_pixel(0, 0, [0; 4]);
        let mut selection = Selection::default();
        mesh_warp(
            &mut layer,
            &mut selection,
            4,
            1,
            [(0.5, 0.); 4],
            &mut History::default(),
        );
        assert_eq!(mask_value(&layer, 1), 128);
    }

    #[test]
    fn transforms_preserve_unrelated_fully_black_mask_tiles() {
        let width = TILE_SIZE * 2;
        for operation in 0..3 {
            let mut layer = sparse_mask_layer(width);
            layer
                .mask
                .as_mut()
                .unwrap()
                .ensure_tile_filled(TILE_SIZE, 0, [0; 4]);
            let mut selection = Selection {
                mask: vec![0; width as usize],
                active: true,
            };
            selection.mask[0] = 255;
            match operation {
                0 => translate_selection(&mut layer, &mut selection, width, 1, 1, 0),
                1 => transform_selection(
                    &mut layer,
                    &mut selection,
                    width,
                    1,
                    -1.,
                    1.,
                    0.,
                    &mut History::default(),
                ),
                _ => mesh_warp(
                    &mut layer,
                    &mut selection,
                    width,
                    1,
                    [(1., 0.); 4],
                    &mut History::default(),
                ),
            }
            assert_eq!(mask_value(&layer, TILE_SIZE), 0, "operation {operation}");
        }
    }
}

#[cfg(test)]
mod masked_transform_regression_tests {
    use super::*;

    fn masked_row(colors: &[[u8; 4]], masks: &[u8]) -> Document {
        let mut doc = Document::new(colors.len() as u32, 1);
        let mut mask = TilePixels::new(doc.width, 1);
        mask.ensure_tile_filled(0, 0, [255; 4]);
        for (x, (&color, &coverage)) in colors.iter().zip(masks).enumerate() {
            doc.layers[0].pixels.set_pixel(x as u32, 0, color);
            mask.set_pixel(x as u32, 0, [coverage; 4]);
        }
        doc.layers[0].mask = Some(mask);
        doc
    }

    fn apply(doc: &mut Document, selection: &mut Selection, sx: f32, sy: f32, angle: f32) {
        let mut history = History::default();
        history.begin();
        transform_selection(
            &mut doc.layers[0],
            selection,
            doc.width,
            doc.height,
            sx,
            sy,
            angle,
            &mut history,
        );
        history.commit();
    }

    fn assert_visible(doc: &Document, expected: &[[f64; 4]]) {
        for (index, (pixel, color)) in composite_transparent(doc)
            .chunks_exact(4)
            .zip(expected)
            .enumerate()
        {
            let alpha = (color[3] * 255.0).round() as i32;
            assert!(
                (i32::from(pixel[3]) - alpha).abs() <= 1,
                "alpha at {index}: {pixel:?}, expected {alpha}"
            );
            if color[3] == 0.0 {
                assert_eq!(pixel, [0; 4], "hidden paint became visible at {index}");
            } else if pixel[3] > 0 {
                for channel in 0..3 {
                    let value = (color[channel] / color[3]).round() as i32;
                    assert!(
                        (i32::from(pixel[channel]) - value).abs() <= 1,
                        "color at {index}: {pixel:?}, expected {color:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn masked_transform_soft_cut_preserves_hidden_and_gray_source() {
        for mask in [0, 128] {
            let mut doc = masked_row(&[[255, 0, 0, 255]; 3], &[mask; 3]);
            let mut selection = Selection {
                mask: vec![128, 128, 0],
                active: true,
            };
            apply(&mut doc, &mut selection, 3.0, 1.0, 0.0);
            let rendered = composite_transparent(&doc);
            // x=0 samples x=1/3, where both source taps have 128/255 coverage.
            // The destination cut has the same coverage, restoring the original visible alpha.
            assert_eq!(rendered[3], mask);
            let source = 128.0 / 255.0 * f64::from(mask) / 255.0;
            let base = f64::from(mask) / 255.0;
            let expected = ((source + base * (1.0 - source)) * 255.0).round() as i32;
            assert!((i32::from(rendered[11]) - expected).abs() <= 1);
            if mask == 0 {
                assert!(rendered.chunks_exact(4).all(|pixel| pixel[3] == 0));
            }
        }
    }

    #[test]
    fn masked_transform_composites_visible_many_to_one_and_partial_overlap() {
        let colors = [[255, 0, 0, 64], [0, 0, 255, 180], [0, 255, 0, 200]];
        for masks in [
            [0, 255, 0],
            [255, 255, 0],
            [128, 64, 200],
            [0, 0, 128],
            [255, 0, 255],
        ] {
            for coverage in [[255, 0, 255], [128, 0, 200]] {
                let mut doc = masked_row(&colors, &masks);
                let mut selection = Selection {
                    mask: coverage.to_vec(),
                    active: true,
                };
                // At 2x the outer destinations sample x=0.5 and 1.5.
                // The middle tap is unselected, so each receives half of one endpoint.
                let mut expected = colors
                    .iter()
                    .zip(masks)
                    .zip(coverage)
                    .map(|((&pixel, mask), selected)| {
                        let remaining = f64::from(pixel[3]) * (1.0 - f64::from(selected) / 255.0);
                        let alpha = remaining / 255.0 * f64::from(mask) / 255.0;
                        [
                            f64::from(pixel[0]) * alpha,
                            f64::from(pixel[1]) * alpha,
                            f64::from(pixel[2]) * alpha,
                            alpha,
                        ]
                    })
                    .collect::<Vec<_>>();
                for (src, dst) in [(0, 0), (2, 2)] {
                    let alpha = f64::from(colors[src][3]) / 255.0 * f64::from(masks[src]) / 255.0
                        * f64::from(coverage[src])
                        / 255.0
                        * 0.5;
                    for channel in 0..3 {
                        expected[dst][channel] += f64::from(colors[src][channel]) * alpha;
                    }
                    // Half of the cut returns and fits entirely in the vacated area.
                    expected[dst][3] += alpha;
                }
                apply(&mut doc, &mut selection, 2., 1.0, 0.0);
                assert_visible(&doc, &expected);
            }
        }
    }

    #[test]
    fn masked_transform_many_tiny_contributions_round_once_and_mask_is_continuous() {
        let mut results = Vec::new();
        for mask in [254, 255] {
            let mut doc = Document::new(24, 24);
            for y in 0..24 {
                for x in 0..24 {
                    doc.layers[0].pixels.set_pixel(x, y, [255, 0, 0, 1]);
                }
            }
            let mut layer_mask = TilePixels::new(24, 24);
            layer_mask.ensure_tile_filled(0, 0, [mask; 4]);
            doc.layers[0].mask = Some(layer_mask);
            let mut selection = Selection {
                mask: vec![255; 24 * 24],
                active: true,
            };
            // Bilinear weights sum to one on a uniform band even under strong minification.
            let expected_raw_alpha = 1.0_f64 / 255.;
            let expected_alpha = expected_raw_alpha * f64::from(mask) / 255.;
            apply(&mut doc, &mut selection, 0.1, 0.1, 0.0);
            assert_eq!(
                doc.layers[0].pixels.pixel(11, 12)[3],
                (expected_raw_alpha * 255.0).round() as u8
            );
            let rendered = composite_transparent(&doc);
            let alpha = rendered[(12 * 24 + 11) * 4 + 3];
            assert!((f64::from(alpha) - (expected_alpha * 255.0).round()).abs() <= 1.0);
            results.push(alpha);
        }
        assert!(
            results[0].abs_diff(results[1]) <= 1,
            "one mask level changed alpha by {results:?}"
        );
    }

    #[test]
    fn masked_transform_low_alpha_uses_final_raw_alpha_for_mask_quantization() {
        for source_alpha in [1, 2] {
            for mask in [0, 1, 64, 128, 254, 255] {
                let mut doc = Document::new(2, 2);
                for y in 0..2 {
                    for x in 0..2 {
                        doc.layers[0]
                            .pixels
                            .set_pixel(x, y, [255, 0, 0, source_alpha]);
                    }
                }
                let mut layer_mask = TilePixels::new(2, 2);
                layer_mask.ensure_tile_filled(0, 0, [mask; 4]);
                doc.layers[0].mask = Some(layer_mask);
                let mut selection = Selection {
                    mask: vec![255; 4],
                    active: true,
                };
                let raw = f64::from(source_alpha) / 255.;
                let visible = raw * f64::from(mask) / 255.;
                apply(&mut doc, &mut selection, 2., 2., 0.0);
                assert_eq!(
                    doc.layers[0].pixels.pixel(0, 0)[3],
                    (raw * 255.0).round() as u8
                );
                let rendered = composite_transparent(&doc);
                assert!((i32::from(rendered[3]) - (visible * 255.0).round() as i32).abs() <= 1);
                if mask == 0 {
                    assert_eq!(&rendered[..4], &[0; 4]);
                }
            }
        }
    }

    #[test]
    fn masked_transform_zero_weight_underflow_keeps_destination_mask() {
        let mut doc = Document::new(3, 2);
        doc.layers[0].pixels.set_pixel(2, 0, [255, 0, 0, 255]);
        let mut mask = TilePixels::new(3, 2);
        mask.ensure_tile_filled(0, 0, [255; 4]);
        mask.set_pixel(2, 0, [128; 4]);
        mask.set_pixel(2, 1, [77; 4]);
        doc.layers[0].mask = Some(mask);
        let mut selection = Selection {
            mask: vec![1, 0, 1, 0, 0, 0],
            active: true,
        };
        // This positive bilinear tap is the smallest subnormal. Multiplying
        // by selection coverage 1/255 underflows its contribution to zero.
        apply(&mut doc, &mut selection, 1.0, 1.0, f32::from_bits(1));
        assert_eq!(doc.layers[0].mask.as_ref().unwrap().pixel(2, 1)[0], 77);
        assert_eq!(doc.layers[0].pixels.pixel(2, 1), [0; 4]);
    }

    #[test]
    fn masked_transform_white_mask_and_unmasked_match_for_selection_and_whole_layer() {
        for active in [false, true] {
            for (sx, sy, angle) in [
                (3.0, 1.0, 0.0),
                (0.1, 0.1, 0.0),
                (-1.0, 1.0, 0.0),
                (0.7, 0.9, 0.3),
            ] {
                let mut plain = Document::new(4, 3);
                for y in 0..3 {
                    for x in 0..4 {
                        plain.layers[0].pixels.set_pixel(
                            x,
                            y,
                            [
                                (x * 60) as u8,
                                (y * 90) as u8,
                                40,
                                (50 + x * 20 + y * 30) as u8,
                            ],
                        );
                    }
                }
                let mut masked = plain.clone();
                let mut mask = TilePixels::new(4, 3);
                mask.ensure_tile_filled(0, 0, [255; 4]);
                masked.layers[0].mask = Some(mask);
                let mut selected = Selection {
                    mask: vec![128; 12],
                    active,
                };
                let mut masked_selected = Selection {
                    mask: selected.mask.clone(),
                    active,
                };
                apply(&mut plain, &mut selected, sx, sy, angle);
                apply(&mut masked, &mut masked_selected, sx, sy, angle);
                assert_eq!(
                    masked.layers[0].pixels.to_dense(),
                    plain.layers[0].pixels.to_dense()
                );
                assert_eq!(
                    composite_transparent(&masked),
                    composite_transparent(&plain)
                );
                assert_eq!(masked_selected.mask, selected.mask);
                assert!(
                    !masked.layers[0]
                        .mask
                        .as_ref()
                        .unwrap()
                        .has_allocated_tiles()
                );
            }
        }
    }

    #[test]
    fn masked_transform_single_contribution_identity_and_whole_hidden_layer_controls() {
        let mut doc = masked_row(
            &[[255, 0, 0, 200], [0, 0, 255, 180], [0, 255, 0, 60]],
            &[128, 0, 64],
        );
        let before = doc.layers[0].pixels.to_dense();
        let before_mask = doc.layers[0].mask.as_ref().unwrap().to_dense();
        let mut selection = Selection {
            mask: vec![255, 0, 0],
            active: true,
        };
        apply(&mut doc, &mut selection, -1.0, 1.0, 0.0);
        assert_eq!(doc.layers[0].pixels.to_dense(), before);
        assert_eq!(doc.layers[0].mask.as_ref().unwrap().to_dense(), before_mask);
        let mut history = History::default();
        history.begin();
        transform_selection(
            &mut doc.layers[0],
            &mut selection,
            3,
            1,
            1.0,
            1.0,
            0.0,
            &mut history,
        );
        history.commit();
        assert!(!history.can_undo());
        assert_eq!(doc.layers[0].pixels.to_dense(), before);
        assert_eq!(doc.layers[0].mask.as_ref().unwrap().to_dense(), before_mask);
        let mut hidden = masked_row(&[[255, 0, 0, 255]; 3], &[0; 3]);
        apply(&mut hidden, &mut Selection::default(), 0.5, 1.0, 0.0);
        assert!(
            composite_transparent(&hidden)
                .chunks_exact(4)
                .all(|pixel| pixel[3] == 0)
        );
        assert_eq!(hidden.layers[0].pixels.pixel(0, 0), [0; 4]);
        assert_eq!(hidden.layers[0].pixels.pixel(1, 0), [255, 0, 0, 255]);
        assert_eq!(hidden.layers[0].pixels.pixel(2, 0), [0; 4]);
        assert_eq!(hidden.layers[0].mask.as_ref().unwrap().pixel(1, 0)[0], 0);
    }
}

#[cfg(test)]
mod mesh_mask_regression_tests {
    use super::*;

    fn assert_white_mesh_matches_unmasked(alphas: [u8; 2], selected: [u8; 4], dx: f32) {
        for explicit_white_tile in [false, true] {
            let mut plain = Document::new(4, 1);
            plain.layers[0]
                .pixels
                .set_pixel(0, 0, [11, 29, 47, alphas[0]]);
            plain.layers[0]
                .pixels
                .set_pixel(1, 0, [97, 53, 23, alphas[1]]);
            let mut white = plain.clone();
            let mut mask = TilePixels::new(4, 1);
            if explicit_white_tile {
                mask.ensure_tile_filled(0, 0, [255; 4]);
            }
            white.layers[0].mask = Some(mask);
            let (plain_selection, _) = warp(&mut plain, &selected, dx);
            let (white_selection, _) = warp(&mut white, &selected, dx);
            assert_eq!(
                plain.layers[0].pixels.to_dense(),
                white.layers[0].pixels.to_dense()
            );
            assert_eq!(plain_selection.mask, white_selection.mask);
            for x in 0..4 {
                assert_eq!(
                    sample(&white, x).1,
                    255,
                    "white mask changed at {x}: alphas={alphas:?}, selection={selected:?}, dx={dx}"
                );
            }
            assert_eq!(composite_transparent(&plain), composite_transparent(&white));
        }
    }

    #[test]
    fn mesh_white_low_alpha_matches_unmasked() {
        // These fractional alphas include both half-integer byte rounding and
        // values whose multiply-by-255/divide-by-255 round trip is not exact.
        for (alphas, coverage, dx) in [
            ([73, 0], 128, 0.625),
            ([107, 0], 255, 0.875),
            ([1, 2], 255, 0.5),
            ([1, 2], 128, 0.5),
            ([2, 3], 255, 0.5),
        ] {
            assert_white_mesh_matches_unmasked(alphas, [coverage; 4], dx);
        }
    }

    #[test]
    fn mesh_white_retained_low_alpha_matches_unmasked() {
        // A transparent source leaves raw destination alpha 4 * 36 / 255,
        // which rounds to 1; a white mask must still encode full visibility.
        assert_white_mesh_matches_unmasked([0, 4], [255, 219, 0, 0], 1.0);
    }

    fn warp(doc: &mut Document, selected: &[u8], dx: f32) -> (Selection, History) {
        let mut selection = Selection {
            active: true,
            mask: selected.to_vec(),
        };
        let mut history = History::default();
        history.begin();
        mesh_warp_grid(
            &mut doc.layers[0],
            &mut selection,
            doc.width,
            doc.height,
            2,
            2,
            &[[dx, 0.]; 4],
            &mut history,
        );
        history.record_selection_change(
            true,
            selected.to_vec(),
            selection.active,
            selection.mask.clone(),
        );
        history.commit();
        (selection, history)
    }
    fn sample(doc: &Document, x: u32) -> ([u8; 4], u8, f64) {
        let layer = &doc.layers[0];
        let raw = layer.pixels.pixel(x, 0);
        let mask = layer
            .mask
            .as_ref()
            .map_or(255, |m| m.pixel_or_tile_default(x, 0, [255; 4])[0]);
        (raw, mask, f64::from(raw[3]) * f64::from(mask) / 255.)
    }
    fn masked_doc() -> Document {
        let mut doc = Document::new(4, 1);
        let mut mask = TilePixels::new(4, 1);
        mask.ensure_tile_filled(0, 0, [255; 4]);
        mask.set_pixel(0, 0, [0; 4]);
        doc.layers[0].mask = Some(mask);
        doc
    }
    #[test]
    fn half_selected_black_mask_stays_hidden_at_source() {
        let mut doc = masked_doc();
        doc.layers[0].pixels.set_pixel(0, 0, [255, 0, 0, 255]);
        let original = doc.layers[0].pixels.to_dense();
        let (_, mut history) = warp(&mut doc, &[128, 0, 0, 0], 1.);
        let after = sample(&doc, 0);
        println!("case1 source raw/mask/visible={after:?}; independent expected_visible=0");
        history.undo_document(&mut doc);
        assert_eq!(doc.layers[0].pixels.to_dense(), original);
        assert_eq!(sample(&doc, 0).1, 0);
        history.redo_document(&mut doc);
        assert_eq!(sample(&doc, 0), after);
        assert_eq!(after.2, 0.);
    }
    #[test]
    fn hidden_red_does_not_hide_visible_blue_destination() {
        let mut doc = masked_doc();
        doc.layers[0].pixels.set_pixel(0, 0, [255, 0, 0, 255]);
        doc.layers[0].pixels.set_pixel(1, 0, [0, 0, 255, 255]);
        let _ = warp(&mut doc, &[128, 0, 0, 0], 1.);
        let actual = sample(&doc, 1);
        println!(
            "case2 dest raw/mask/visible={actual:?}; independent expected=[0,0,255] visible_alpha=255"
        );
        assert_eq!(actual.2, 255.);
        assert_eq!(actual.0[..3], [0, 0, 255]);
    }
    #[test]
    fn fractional_selection_filters_out_unselected_green() {
        let mut doc = Document::new(4, 1);
        doc.layers[0].pixels.set_pixel(0, 0, [255, 0, 0, 255]);
        doc.layers[0].pixels.set_pixel(1, 0, [0, 255, 0, 255]);
        doc.layers[0].pixels.set_pixel(2, 0, [255, 0, 0, 255]);
        let _ = warp(&mut doc, &[255, 0, 255, 0], 0.5);
        let actual = sample(&doc, 2);
        println!(
            "case3 dest raw/mask/visible={actual:?}; independent selected-premul bilinear expected=[255,0,0,128]"
        );
        assert_eq!(actual.0, [255, 0, 0, 128]);
    }
    #[test]
    fn mesh_identity_preserves_pixels_mask_selection_and_history() {
        let mut doc = masked_doc();
        doc.layers[0].pixels.set_pixel(0, 0, [255, 0, 0, 255]);
        let before = doc.layers[0].pixels.to_dense();
        let (selection, history) = warp(&mut doc, &[128, 0, 0, 0], 0.);
        assert_eq!(doc.layers[0].pixels.to_dense(), before);
        assert_eq!(sample(&doc, 0).1, 0);
        assert_eq!(selection.mask, [128, 0, 0, 0]);
        assert!(!history.can_undo());
    }
    #[test]
    fn no_mask_integer_mesh_move_keeps_full_selection_and_history() {
        let mut doc = Document::new(4, 1);
        doc.layers[0].pixels.set_pixel(0, 0, [255, 0, 0, 255]);
        let (selection, mut history) = warp(&mut doc, &[255, 0, 0, 0], 1.);
        assert_eq!(sample(&doc, 1).0, [255, 0, 0, 255]);
        assert_eq!(sample(&doc, 0).0, [0; 4]);
        assert_eq!(selection.mask, [0, 255, 0, 0]);
        assert!(doc.layers[0].mask.is_none());
        history.undo_document(&mut doc);
        assert_eq!(sample(&doc, 0).0, [255, 0, 0, 255]);
        history.redo_document(&mut doc);
        assert_eq!(sample(&doc, 1).0, [255, 0, 0, 255]);
    }
    #[test]
    fn full_selection_no_mask_keeps_normal_bilinear_colour() {
        let mut doc = Document::new(4, 1);
        doc.layers[0].pixels.set_pixel(0, 0, [255, 0, 0, 255]);
        doc.layers[0].pixels.set_pixel(1, 0, [0, 255, 0, 255]);
        let _ = warp(&mut doc, &[255; 4], 0.5);
        assert_eq!(sample(&doc, 1).0, [128, 128, 0, 255]);
        assert!(doc.layers[0].mask.is_none());
    }
    #[test]
    fn fully_hidden_mesh_keeps_raw_colour_but_remains_hidden() {
        let mut doc = masked_doc();
        doc.layers[0].mask.as_mut().unwrap().set_pixel(1, 0, [0; 4]);
        doc.layers[0].pixels.set_pixel(0, 0, [255, 0, 0, 255]);
        doc.layers[0].pixels.set_pixel(1, 0, [0, 255, 0, 255]);
        let _ = warp(&mut doc, &[255; 4], 0.5);
        let value = sample(&doc, 1);
        assert_eq!(value.0, [128, 128, 0, 255]);
        assert_eq!(value.1, 0);
        assert_eq!(value.2, 0.);
    }
    #[test]
    fn bilinear_mask_sampling_excludes_hidden_colour() {
        let mut doc = masked_doc();
        doc.layers[0].pixels.set_pixel(0, 0, [255, 0, 0, 255]);
        doc.layers[0].pixels.set_pixel(1, 0, [0, 0, 255, 255]);
        let _ = warp(&mut doc, &[255; 4], 0.5);
        let value = sample(&doc, 1);
        assert_eq!(value.0, [0, 0, 255, 255]);
        assert_eq!(value.1, 128);
    }
    #[test]
    fn gray_soft_mesh_overlap_respects_destination_cut() {
        for destination_selection in [0, 128] {
            let mut doc = masked_doc();
            doc.layers[0]
                .mask
                .as_mut()
                .unwrap()
                .set_pixel(0, 0, [64; 4]);
            doc.layers[0]
                .mask
                .as_mut()
                .unwrap()
                .set_pixel(1, 0, [128; 4]);
            doc.layers[0].pixels.set_pixel(0, 0, [255, 0, 0, 255]);
            doc.layers[0].pixels.set_pixel(1, 0, [0, 0, 255, 255]);
            let _ = warp(&mut doc, &[128, destination_selection, 0, 0], 1.);
            let actual = sample(&doc, 1);
            let source_visible = 128. / 255. * 64. / 255.;
            let retained_blue = (1. - f64::from(destination_selection) / 255.) * 128. / 255.;
            let blue_visible = if destination_selection == 0 {
                retained_blue * (1. - source_visible)
            } else {
                retained_blue
            };
            let expected = source_visible + blue_visible;
            let red = (255. * source_visible / expected).round() as u8;
            let blue = (255. * blue_visible / expected).round() as u8;
            println!(
                "gray sel={destination_selection} actual={actual:?} oracle_rgb=[{red},0,{blue}] oracle_visible_alpha={}",
                expected * 255.
            );
            assert_eq!(actual.0[..3], [red, 0, blue]);
            assert!((actual.2 / 255. - expected).abs() <= 0.51 / 255.);
            assert_eq!(sample(&doc, 0).1, 64);
        }
    }
}
