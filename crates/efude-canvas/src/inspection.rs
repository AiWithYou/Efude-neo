// SPDX-FileCopyrightText: 2026 AiWithYou
// SPDX-License-Identifier: MIT OR Apache-2.0
//! Read-only finishing checks. Results are candidates, not automatic corrections.
use crate::{Document, LayerKind, TILE_SIZE};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};

/// Counts include every component. Keep a bounded sample of each kind so
/// hundreds of early specks cannot hide a later hole.
pub const CANDIDATES_PER_KIND: usize = 500;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Hole,
    Speck,
    Outside,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub kind: Kind,
    /// Inclusive minimum, exclusive maximum in document pixels.
    pub bounds: [u32; 4],
    pub area: u64,
}

#[derive(Clone, Debug)]
pub struct Options {
    pub alpha_threshold: u8,
    pub hole_area: u32,
    pub speck_area: u32,
    pub finishing_bounds: Option<[u32; 4]>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            alpha_threshold: 8,
            hole_area: 64,
            speck_area: 16,
            finishing_bounds: None,
        }
    }
}

#[derive(Default, Debug)]
pub struct Report {
    pub candidates: Vec<Candidate>,
    pub counts: [usize; 3],
    pub hidden_layers: usize,
}

pub fn effectively_visible(doc: &Document, layer: &crate::Layer) -> bool {
    if !layer.visible || layer.opacity <= 0.0 {
        return false;
    }
    let mut parent = layer.parent_id;
    for _ in 0..doc.layers.len() {
        let Some(group) = parent.and_then(|id| doc.layers.iter().find(|group| group.id == id))
        else {
            break;
        };
        if !group.visible || group.opacity <= 0.0 {
            return false;
        }
        parent = group.parent_id;
    }
    true
}

fn filled<T: Clone>(count: usize, value: T) -> Result<Vec<T>, String> {
    let mut values = Vec::new();
    values
        .try_reserve_exact(count)
        .map_err(|_| "チェックに必要なメモリを確保できません")?;
    values.resize(count, value);
    Ok(values)
}

fn cancelled(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        Err("チェックを中止しました".into())
    } else {
        Ok(())
    }
}

/// Immutable inputs for a background check. Vector strokes have already
/// been rasterized in their layer tiles. Keep only the data the check reads.
pub struct Snapshot {
    document: Document,
    selected: HashSet<u64>,
}

impl Snapshot {
    pub fn new(doc: &Document, layer_ids: &[u64]) -> Self {
        let selected = layer_ids.iter().copied().collect();
        let (_, sources) = input_layers(doc, &selected);
        let layers = sources
            .map(|l| crate::Layer {
                visible: l.visible,
                opacity: l.opacity,
                clipping: l.clipping,
                kind: l.kind,
                parent_id: l.parent_id,
                pixels: l.pixels.clone(),
                mask: l.mask.clone(),
                tone: l.tone,
                ..crate::Layer::new(l.id, "", doc.width, doc.height)
            })
            .collect();
        Self {
            document: Document {
                width: doc.width,
                height: doc.height,
                dpi: doc.dpi,
                layers,
                guide: None,
                metadata: Default::default(),
            },
            selected,
        }
    }

    pub fn inspect(&self, options: &Options, cancel: &AtomicBool) -> Result<Report, String> {
        inspect_selected(&self.document, &self.selected, options, cancel)
    }
}

// Only non-clipped layers below the highest selected clipping layer can
// contribute a base. Leave folders in place for ancestor visibility and masks.
fn input_layers<'a>(
    doc: &'a Document,
    selected: &'a HashSet<u64>,
) -> (bool, impl Iterator<Item = &'a crate::Layer>) {
    let last_clip = doc
        .layers
        .iter()
        .rposition(|l| l.clipping && selected.contains(&l.id));
    let sources = doc.layers.iter().enumerate().filter_map(move |(i, layer)| {
        (layer.kind == LayerKind::Folder
            || selected.contains(&layer.id)
            || (!layer.clipping && last_clip.is_some_and(|last| i < last)))
        .then_some(layer)
    });
    (last_clip.is_some(), sources)
}

// An empty tile row connects to the paper edge and separates even diagonal
// ink. Consecutive occupied rows share one rectangle, including any internal
// gaps. Its exposed edges therefore cannot enclose a transparent hole.
fn ink_bands(spans: &[(u32, u32)], height: u32) -> Vec<[u32; 4]> {
    let mut bands: Vec<[u32; 4]> = Vec::new();
    for (row, &(left, right)) in spans.iter().enumerate() {
        if left >= right {
            continue;
        }
        let top = row as u32 * TILE_SIZE;
        let bottom = (top + TILE_SIZE).min(height);
        if let Some(last) = bands.last_mut()
            && last[3] == top
        {
            last[0] = last[0].min(left);
            last[2] = last[2].max(right);
            last[3] = bottom;
        } else {
            bands.push([left, top, right, bottom]);
        }
    }
    bands
}

/// Composite the chosen layers into a reusable alpha buffer, top band first.
/// Excluded layers contribute to the clipping base only.
fn alpha_bands(
    doc: &Document,
    selected: &HashSet<u64>,
    cancel: &AtomicBool,
    mut visit: impl FnMut([u32; 4], &mut [u8]) -> Result<(), String>,
) -> Result<(), String> {
    cancelled(cancel)?;
    let (has_clipping, inputs) = input_layers(doc, selected);
    let mut base = if has_clipping {
        filled((TILE_SIZE * TILE_SIZE) as usize, 0f32)?
    } else {
        Vec::new()
    };
    let indices: HashMap<_, _> = doc
        .layers
        .iter()
        .enumerate()
        .map(|(i, l)| (l.id, i))
        .collect();
    // Bin references, not pixels. Preserve bottom-to-top order within each
    // tile and do not scan a full layer stack at every empty canvas tile.
    let columns = doc.width.div_ceil(TILE_SIZE);
    let rows = doc.height.div_ceil(TILE_SIZE);
    let mut tiles = vec![Vec::new(); (columns * rows) as usize];
    let mut spans = vec![(doc.width, 0); rows as usize];
    let mut sources = Vec::new();
    for layer in inputs.filter(|l| l.kind == LayerKind::Raster) {
        cancelled(cancel)?;
        let include = selected.contains(&layer.id);
        let mut visible = layer.visible;
        let mut opacity = layer.opacity.clamp(0.0, 1.0);
        let mut masks = Vec::new();
        let mut parent = layer.parent_id;
        for _ in 0..doc.layers.len() {
            let Some(group) = parent
                .and_then(|id| indices.get(&id))
                .map(|&i| &doc.layers[i])
            else {
                break;
            };
            visible &= group.visible;
            opacity *= group.opacity.clamp(0.0, 1.0);
            if let Some(mask) = &group.mask {
                masks.push(mask);
            }
            parent = group.parent_id;
        }
        if !visible || opacity <= 0.0 {
            continue;
        }
        masks.extend(layer.mask.iter());
        let source = sources.len();
        sources.push((layer, include, opacity, masks));
        for ((tx, ty), tile) in layer.pixels.tiles() {
            if tx < columns && ty < rows {
                tiles[(ty * columns + tx) as usize].push((source, tile));
                if include {
                    let (left, right) = &mut spans[ty as usize];
                    *left = (*left).min(tx * TILE_SIZE);
                    *right = (*right).max(((tx + 1) * TILE_SIZE).min(doc.width));
                }
            }
        }
    }
    let mut out = Vec::new();
    for band @ [left, top, right, bottom] in ink_bands(&spans, doc.height) {
        cancelled(cancel)?;
        let width = right - left;
        let count = (width * (bottom - top)) as usize;
        out.clear();
        out.try_reserve_exact(count)
            .map_err(|_| "チェックに必要なメモリを確保できません")?;
        out.resize(count, 0);
        let first = (top / TILE_SIZE * columns) as usize;
        let end = (bottom.div_ceil(TILE_SIZE) * columns) as usize;
        for (offset, stack) in tiles[first..end].iter().enumerate() {
            if !stack.iter().any(|&(source, _)| sources[source].1) {
                continue;
            }
            let index = (first + offset) as u32;
            let (tx, ty) = (index % columns, index / columns);
            let (ox, oy) = (tx * TILE_SIZE, ty * TILE_SIZE);
            base.fill(0.0);
            for &(source, tile) in stack {
                cancelled(cancel)?;
                let (layer, include, opacity, ref masks) = sources[source];
                // Tint changes only RGB. Tone can change the alpha being checked.
                let tile = crate::tone_display_tile(layer, doc.dpi, tx, ty, (0, 0), tile);
                let masks: Vec<_> = masks.iter().filter_map(|m| m.tile_data(tx, ty)).collect();
                for y in 0..TILE_SIZE.min(doc.height - oy) {
                    for x in 0..TILE_SIZE.min(doc.width - ox) {
                        let local = (y * TILE_SIZE + x) as usize;
                        let i = local * 4;
                        let p = ((oy - top + y) * width + (ox - left) + x) as usize;
                        let mut sa = tile[i + 3] as f32 / 255.0 * opacity;
                        for mask in &masks {
                            sa *= mask[i] as f32 / 255.0;
                        }
                        if layer.clipping {
                            sa *= base[local];
                        }
                        if sa <= 0.0 {
                            continue;
                        }
                        if include {
                            let da = out[p] as f32 / 255.0;
                            out[p] =
                                ((sa + da * (1.0 - sa)) * 255.0).round().clamp(0.0, 255.0) as u8;
                        }
                        if has_clipping && !layer.clipping {
                            // Match the renderer: earlier clipped ink must not
                            // enlarge the coverage supplied to later clipping runs.
                            base[local] = sa + base[local] * (1.0 - sa);
                        }
                    }
                }
            }
        }
        visit(band, &mut out)?;
    }
    Ok(())
}

/// Inspect immutable snapshots on a worker. Zero area disables that category.
pub fn inspect(
    doc: &Document,
    layer_ids: &[u64],
    options: &Options,
    cancel: &AtomicBool,
) -> Result<Report, String> {
    let selected = layer_ids.iter().copied().collect();
    inspect_selected(doc, &selected, options, cancel)
}

fn inspect_selected(
    doc: &Document,
    selected: &HashSet<u64>,
    options: &Options,
    cancel: &AtomicBool,
) -> Result<Report, String> {
    if !crate::valid_document_dimensions(doc.width, doc.height) || selected.is_empty() {
        return Err("チェック対象のレイヤーまたは画像サイズが不正です".into());
    }
    if !selected.iter().all(|id| {
        doc.layers
            .iter()
            .any(|l| l.id == *id && l.kind == LayerKind::Raster)
    }) {
        return Err("チェック対象のレイヤーがありません".into());
    }
    let hidden_layers = doc
        .layers
        .iter()
        .filter(|layer| selected.contains(&layer.id) && !effectively_visible(doc, layer))
        .count();
    if hidden_layers == selected.len() {
        return Err(
            "対象レイヤーがすべて非表示または不透明度0です。表示状態を確認してください".into(),
        );
    }
    if options
        .finishing_bounds
        .is_some_and(|[x, y, right, bottom]| {
            x >= right.min(doc.width) || y >= bottom.min(doc.height)
        })
    {
        return Err("仕上がり範囲が空です".into());
    }
    let mut report = Report {
        hidden_layers,
        ..Report::default()
    };
    alpha_bands(doc, selected, cancel, |band, mask| {
        for chunk in mask.chunks_mut(4096) {
            cancelled(cancel)?;
            for value in chunk {
                *value = u8::from(*value > options.alpha_threshold);
            }
        }
        inspect_band(band, mask, options, cancel, &mut report)
    })?;
    Ok(report)
}

// Either colour has the same meaning once queued. Adjacent visited runs
// can then be skipped together in later scans.
const VISITED: u8 = 2;
const RUN_BLOCK: usize = 32;

fn inspect_band(
    [x0, y0, right, bottom]: [u32; 4],
    mask: &mut [u8],
    options: &Options,
    cancel: &AtomicBool,
    report: &mut Report,
) -> Result<(), String> {
    let (width, height) = (right - x0, bottom - y0);
    // A valid trim may lie wholly outside this band. In that case all its
    // ink is outside, even when the local trim collapses to a single edge.
    let finishing = options.finishing_bounds.map(|[x, y, r, b]| {
        [
            x.saturating_sub(x0),
            y.saturating_sub(y0),
            r.saturating_sub(x0),
            b.saturating_sub(y0),
        ]
    });
    let mut record = |kind, [x, y, r, b]: [u32; 4], area| {
        add(report, kind, [x + x0, y + y0, r + x0, b + y0], area);
    };
    // Mark whole horizontal runs when enqueuing. Large components must still
    // be completely visited, even after exceeding the candidate area limit.
    let mut stack = Vec::new();
    for y in 0..height {
        cancelled(cancel)?;
        let mut x = 0;
        while x < width {
            let row = &mask[(y * width + x) as usize..((y + 1) * width) as usize];
            let color = row[0];
            if color == VISITED
                || (color == 0 && options.hole_area == 0)
                || (color == 1 && options.speck_area == 0 && finishing.is_none())
            {
                x += run_len(row);
                continue;
            }
            let first = mark_run(mask, width, y, x, color);
            x = first.1 + 1;
            stack.push((y, first.0, first.1));
            let mut bounds = [width, height, 0, 0];
            let mut area = 0u64;
            let mut edge = false;
            let mut outside = 0u64;
            let mut outside_bounds = [width, height, 0, 0];
            let mut runs = 0usize;
            while let Some((ry, left, right)) = stack.pop() {
                if runs & 255 == 0 {
                    cancelled(cancel)?;
                }
                runs += 1;
                area += (right - left + 1) as u64;
                bounds[0] = bounds[0].min(left);
                bounds[1] = bounds[1].min(ry);
                bounds[2] = bounds[2].max(right + 1);
                bounds[3] = bounds[3].max(ry + 1);
                edge |= left == 0 || right + 1 == width || ry == 0 || ry + 1 == height;
                if color == 1
                    && let Some(b) = finishing
                {
                    // Count the outside portions of this entire horizontal run.
                    let spans = if ry < b[1] || ry >= b[3] {
                        [(left, right + 1), (0, 0)]
                    } else {
                        [(left, b[0].min(right + 1)), (left.max(b[2]), right + 1)]
                    };
                    for (start, end) in spans {
                        if start < end {
                            outside += u64::from(end - start);
                            outside_bounds[0] = outside_bounds[0].min(start);
                            outside_bounds[1] = outside_bounds[1].min(ry);
                            outside_bounds[2] = outside_bounds[2].max(end);
                            outside_bounds[3] = outside_bounds[3].max(ry + 1);
                        }
                    }
                }
                // The seed is on the topmost row of this component. Every
                // connected run on an earlier row would already have reached it.
                for ny in [
                    (ry > y).then(|| ry - 1),
                    (ry + 1 < height).then_some(ry + 1),
                ]
                .into_iter()
                .flatten()
                {
                    // Eight-connected ink preserves diagonal strokes; four-connected
                    // transparency identifies holes enclosed by those strokes.
                    let mut nx = if color == 1 {
                        left.saturating_sub(1)
                    } else {
                        left
                    };
                    let end = if color == 1 {
                        (right + 1).min(width - 1)
                    } else {
                        right
                    };
                    while nx <= end {
                        let at = (ny * width + nx) as usize;
                        if mask[at] == color {
                            let run = mark_run(mask, width, ny, nx, color);
                            stack.push((ny, run.0, run.1));
                            if stack.len() > 1_000_000 {
                                return Err(
                                    "細かい領域が多すぎます。対象レイヤーを絞ってください".into()
                                );
                            }
                            nx = run.1 + 1;
                        } else {
                            nx += if end - nx + 1 >= RUN_BLOCK as u32 {
                                run_len(&mask[at..(ny * width + end + 1) as usize])
                            } else {
                                1
                            };
                        }
                    }
                }
            }
            if color == 0 && !edge && area <= options.hole_area as u64 {
                record(Kind::Hole, bounds, area);
            }
            if color == 1 && area <= options.speck_area as u64 {
                record(Kind::Speck, bounds, area);
            }
            if outside > 0 {
                record(Kind::Outside, outside_bounds, outside);
            }
        }
    }
    Ok(())
}

/// Scan uniform paper or already visited pixels a block at a time.
/// The caller bounds this non-empty slice to the current scan interval.
#[inline]
fn run_len(row: &[u8]) -> u32 {
    let color = row[0];
    if row.len() < 2 || row[1] != color {
        return 1;
    }
    let mut n = 2;
    while n + RUN_BLOCK <= row.len() && row[n..n + RUN_BLOCK] == [color; RUN_BLOCK] {
        n += RUN_BLOCK;
    }
    while n < row.len() && row[n] == color {
        n += 1;
    }
    n as u32
}

#[inline]
fn mark_run(mask: &mut [u8], width: u32, y: u32, x: u32, color: u8) -> (u32, u32) {
    let row = &mut mask[(y * width) as usize..((y + 1) * width) as usize];
    let mut left = x as usize;
    while left > 0 && row[left - 1] == color {
        left -= 1;
        row[left] = VISITED;
    }
    // Touch short marks directly. A one-pixel stroke should not have to
    // compare 32 neighbours or call a bulk fill before we can advance.
    let mut end = x as usize;
    let head = (end + 4).min(row.len());
    while end < head {
        if row[end] != color {
            return (left as u32, end as u32 - 1);
        }
        row[end] = VISITED;
        end += 1;
    }
    while end + RUN_BLOCK <= row.len() && row[end..end + RUN_BLOCK] == [color; RUN_BLOCK] {
        row[end..end + RUN_BLOCK].fill(VISITED);
        end += RUN_BLOCK;
    }
    while end < row.len() && row[end] == color {
        row[end] = VISITED;
        end += 1;
    }
    (left as u32, end as u32 - 1)
}

fn add(report: &mut Report, kind: Kind, bounds: [u32; 4], area: u64) {
    let count = &mut report.counts[match kind {
        Kind::Hole => 0,
        Kind::Speck => 1,
        Kind::Outside => 2,
    }];
    *count += 1;
    if *count <= CANDIDATES_PER_KIND {
        report.candidates.push(Candidate { kind, bounds, area });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alpha(
        doc: &Document,
        selected: &HashSet<u64>,
        cancel: &AtomicBool,
    ) -> Result<Vec<u8>, String> {
        let mut image = vec![0; (doc.width * doc.height) as usize];
        alpha_bands(doc, selected, cancel, |[x, y, right, _], pixels| {
            for (row, data) in pixels.chunks_exact((right - x) as usize).enumerate() {
                let p = ((y + row as u32) * doc.width + x) as usize;
                image[p..p + data.len()].copy_from_slice(data);
            }
            Ok(())
        })?;
        Ok(image)
    }

    fn inspect_mask(
        width: u32,
        height: u32,
        mask: &mut [u8],
        options: &Options,
        cancel: &AtomicBool,
    ) -> Result<Report, String> {
        let mut report = Report::default();
        inspect_band([0, 0, width, height], mask, options, cancel, &mut report)?;
        Ok(report)
    }

    #[test]
    fn sparse_checks_reuse_only_contiguous_ink_rows_and_keep_document_coordinates() {
        let mut doc = Document::new(1027, 1801);
        let mut clip = crate::Layer::new(2, "Ink", doc.width, doc.height);
        clip.clipping = true;
        // A base tile in every row must not fill the gaps in the chosen layer.
        for y in (0..doc.height).step_by(TILE_SIZE as usize) {
            doc.layers[0].pixels.set_pixel(15, y, [255; 4]);
        }
        let mut dot = |x, y| {
            doc.layers[0].pixels.set_pixel(x, y, [255; 4]);
            clip.pixels.set_pixel(x, y, [255; 4]);
        };
        for y in 510..=512 {
            for x in 510..=512 {
                if (x, y) != (511, 511) {
                    dot(x, y);
                }
            }
        }
        dot(1026, 1280);
        dot(5, 1799);
        dot(6, 1800);
        doc.layers.push(clip);
        let cancel = AtomicBool::new(false);
        let options = Options {
            hole_area: 1,
            speck_area: 2,
            finishing_bounds: Some([510, 510, 512, 1300]),
            ..Default::default()
        };
        let report = Snapshot::new(&doc, &[2])
            .inspect(&options, &cancel)
            .unwrap();
        assert_eq!(report.counts, [1, 2, 3]);
        assert_eq!(
            report
                .candidates
                .iter()
                .map(|c| (c.kind, c.area, c.bounds))
                .collect::<Vec<_>>(),
            [
                (Kind::Outside, 3, [512, 510, 513, 513]),
                (Kind::Hole, 1, [511, 511, 512, 512]),
                (Kind::Speck, 1, [1026, 1280, 1027, 1281]),
                (Kind::Outside, 1, [1026, 1280, 1027, 1281]),
                (Kind::Speck, 2, [5, 1799, 7, 1801]),
                (Kind::Outside, 2, [5, 1799, 7, 1801]),
            ]
        );
        let mut bands = Vec::new();
        alpha_bands(&doc, &HashSet::from([2]), &cancel, |bounds, pixels| {
            bands.push((bounds, pixels.len()));
            Ok(())
        })
        .unwrap();
        assert_eq!(
            bands,
            [
                ([256, 256, 768, 768], 512 * 512),
                ([1024, 1280, 1027, 1536], 3 * 256),
                ([0, 1792, 256, 1801], 256 * 9),
            ]
        );
    }

    #[test]
    fn sparse_checks_skip_unpainted_layers_but_validate_the_original_trim() {
        let doc = Document::new(123, 456);
        let cancel = AtomicBool::new(false);
        let mut options = Options::default();
        assert_eq!(
            inspect(&doc, &[1], &options, &cancel).unwrap().counts,
            [0; 3]
        );
        options.finishing_bounds = Some([123, 0, 124, 200]);
        assert!(inspect(&doc, &[1], &options, &cancel).is_err());
        alpha_bands(&doc, &HashSet::from([1]), &cancel, |_, _| {
            panic!("an empty layer needs no pixel buffer")
        })
        .unwrap();
    }

    #[test]
    fn sparse_checks_apply_result_limits_across_all_bands() {
        let mut doc = Document::new(100, 600);
        for y in [0, 512] {
            for i in 0..300 {
                doc.layers[0]
                    .pixels
                    .set_pixel(2 * (i % 20), y + 2 * (i / 20), [255; 4]);
            }
        }
        let report = inspect(&doc, &[1], &Options::default(), &AtomicBool::new(false)).unwrap();
        assert_eq!(report.counts, [0, 600, 0]);
        assert_eq!(report.candidates.len(), CANDIDATES_PER_KIND);
        assert_eq!(report.candidates[499].bounds, [38, 530, 39, 531]);
    }

    #[test]
    fn horizontal_runs_stop_at_the_first_change_or_slice_end() {
        for value in 0..=3 {
            let mut row = [value; 517];
            for n in 1..row.len() {
                assert_eq!(run_len(&row[..n]), n as u32);
                row[n] ^= 1;
                assert_eq!(run_len(&row), n as u32);
                row[n] = value;
            }
        }
    }

    #[test]
    fn marking_short_and_long_runs_coalesces_visited_pixels_without_crossing_edges() {
        for size in [1, 2, 3, 4, 5, 31, 32, 33, 35, 36, 37, 64, 68, 1024] {
            for start in [0, size / 2, size - 1] {
                let mut row = vec![1; size + 4];
                row[..2].fill(0);
                row[size + 2..].fill(0);
                let width = row.len() as u32;
                assert_eq!(
                    mark_run(&mut row, width, 0, 2 + start as u32, 1),
                    (2, size as u32 + 1)
                );
                assert_eq!(&row[..2], &[0, 0]);
                assert_eq!(&row[size + 2..], &[0, 0]);
                mark_run(&mut row, width, 0, 1, 0);
                assert_eq!(run_len(&row), size as u32 + 2);
            }
        }
    }

    #[test]
    fn run_edges_and_disabled_categories_keep_the_same_bounds() {
        for x in [1u32, 15, 16, 31, 32, 63, 64, 255, 256, 511] {
            let width = x + 3;
            for (holes, specks) in [(0, 0), (1, 1), (0, 1), (1, 0)] {
                let mut mask = vec![0; (width * 7) as usize];
                for y in 1..4 {
                    for i in (x - 1)..=x + 1 {
                        mask[(y * width + i) as usize] = 1;
                    }
                }
                mask[(2 * width + x) as usize] = 0;
                mask[(5 * width + x) as usize] = 1;
                let options = Options {
                    hole_area: holes,
                    speck_area: specks,
                    finishing_bounds: Some([0, 0, x + 1, 7]),
                    ..Default::default()
                };
                let report =
                    inspect_mask(width, 7, &mut mask, &options, &AtomicBool::new(false)).unwrap();
                assert_eq!(report.counts, [holes as usize, specks as usize, 1]);
                assert_eq!(
                    report.candidates[0],
                    Candidate {
                        kind: Kind::Outside,
                        area: 3,
                        bounds: [x + 1, 1, x + 2, 4],
                    }
                );
            }
        }
    }

    #[test]
    fn each_category_keeps_its_first_500_candidates_in_scan_order() {
        let mut report = Report::default();
        for x in 0..525 {
            add(&mut report, Kind::Speck, [x, 0, x + 1, 1], 1);
        }
        add(&mut report, Kind::Hole, [1, 2, 2, 3], 1);
        for x in 0..501 {
            add(&mut report, Kind::Outside, [x, 3, x + 1, 4], 1);
        }
        assert_eq!(report.counts, [1, 525, 501]);
        assert_eq!(report.candidates.len(), 1001);
        assert_eq!(report.candidates[499].bounds, [499, 0, 500, 1]);
        assert_eq!(report.candidates[500].kind, Kind::Hole);
        assert_eq!(report.candidates[1000].bounds, [499, 3, 500, 4]);
    }

    #[test]
    fn clipped_checks_cross_tiles_and_include_only_the_chosen_ink() {
        let mut doc = Document::new(515, 260);
        let mut clip = crate::Layer::new(2, "ink", doc.width, doc.height);
        clip.clipping = true;
        for y in 252..260 {
            for x in 252..260 {
                doc.layers[0].pixels.set_pixel(x, y, [128; 4]);
                if !(255..=256).contains(&x) || !(255..=256).contains(&y) {
                    clip.pixels.set_pixel(x, y, [255; 4]);
                }
            }
        }
        // There is no base under this tile. It must not inherit a previous tile.
        clip.pixels.set_pixel(512, 256, [255; 4]);
        doc.layers[0].pixels.set_pixel(514, 259, [255; 4]);
        doc.layers.push(clip);
        let stop = AtomicBool::new(false);
        let options = Options {
            alpha_threshold: 127,
            finishing_bounds: Some([253, 253, 259, 259]),
            ..Options::default()
        };
        let result = inspect(&doc, &[2], &options, &stop).unwrap();
        assert_eq!(result.counts, [1, 0, 1]);
        assert_eq!(result.candidates[0].bounds, [252, 252, 260, 260]);
        assert_eq!(result.candidates[0].area, 28);
        assert_eq!(result.candidates[1].bounds, [255, 255, 257, 257]);
        assert_eq!(result.candidates[1].area, 4);
        let empty = Options {
            alpha_threshold: 128,
            ..options
        };
        assert_eq!(inspect(&doc, &[2], &empty, &stop).unwrap().counts, [0; 3]);
        assert!(inspect(&doc, &[2], &empty, &AtomicBool::new(true)).is_err());
    }

    #[test]
    fn check_snapshot_shares_tiles_and_leaves_editable_vector_data_behind() {
        let mut doc = Document::new(16, 16);
        doc.metadata.insert("comic".into(), "panels".into());
        doc.layers[0].pixels.set_pixel(2, 2, [255; 4]);
        let mut ink = crate::Layer::new(2, "vector", 16, 16);
        ink.clipping = true;
        ink.vector = Some(vec![crate::VectorStroke {
            points: vec![crate::VectorPoint {
                x: 2.,
                y: 2.,
                width: 1.,
            }],
            anchors: vec![],
            color: [255; 4],
            hardness: 1.,
        }]);
        ink.pixels.set_pixel(2, 2, [255; 4]);
        ink.pixels.set_pixel(9, 9, [255; 4]);
        doc.layers.push(ink);
        doc.layers.push(crate::Layer::new(3, "above", 16, 16));
        let snapshot = Snapshot::new(&doc, &[2]);
        assert_eq!(snapshot.document.layers.len(), 2);
        assert!(snapshot.document.metadata.is_empty());
        let saved = &snapshot.document.layers[1];
        assert!(saved.vector.is_none());
        assert_eq!(
            saved.pixels.tile_data(0, 0).unwrap().as_ptr(),
            doc.layers[1].pixels.tile_data(0, 0).unwrap().as_ptr()
        );
        let stop = AtomicBool::new(false);
        let options = Options::default();
        let expected = inspect(&doc, &[2], &options, &stop).unwrap();
        doc.layers[0].pixels.set_pixel(2, 2, [0; 4]);
        doc.layers[1].pixels.set_pixel(2, 2, [0; 4]);
        let result = snapshot.inspect(&options, &stop).unwrap();
        assert_eq!(result.candidates, expected.candidates);
        assert_eq!(result.counts, [0, 1, 0]);
        assert_eq!(result.candidates[0].bounds, [2, 2, 3, 3]);
        assert_eq!(Snapshot::new(&doc, &[3]).document.layers.len(), 1);
    }

    #[test]
    fn tiled_alpha_matches_display_for_masks_partial_tiles_and_clipping_runs() {
        let (w, h) = (513, 259);
        let mut doc = Document::new(w, h);
        let mut folder = crate::Layer::new(9, "folder", w, h);
        folder.kind = LayerKind::Folder;
        folder.opacity = 0.73;
        let mut mask = crate::TilePixels::new(w, h);
        mask.ensure_tile_filled(256, 256, [92; 4]);
        folder.mask = Some(mask);
        doc.layers.push(folder);
        for id in 2..=5 {
            let mut layer = crate::Layer::new(id, "ink", w, h);
            layer.clipping = id % 2 == 0;
            layer.opacity = 0.61;
            layer.parent_id = Some(9);
            layer.layer_color = Some([10, 250, 240]);
            let mut mask = crate::TilePixels::new(w, h);
            mask.ensure_tile_filled(0, 0, [157; 4]);
            layer.mask = Some(mask);
            doc.layers.push(layer);
        }
        for layer in &mut doc.layers {
            for y in 0..h {
                for x in (y % 7..w).step_by(7) {
                    let a = (x * 313 + y * 719 + layer.id as u32 * 53) as u8;
                    layer.pixels.set_pixel(x, y, [12, 65, 123, a]);
                }
            }
        }
        let chosen = HashSet::from([1, 2, 3, 4, 5]);
        let check = alpha(&doc, &chosen, &AtomicBool::new(false)).unwrap();
        let display = crate::composite_transparent(&doc);
        assert!(
            check
                .iter()
                .zip(display.chunks_exact(4))
                .all(|(a, p)| *a == p[3])
        );
    }

    #[test]
    fn enclosed_hole_speck_and_outside_are_candidates_without_changing_pixels() {
        let mut doc = Document::new(16, 16);
        for y in 2..10 {
            for x in 2..10 {
                doc.layers[0].pixels.set_pixel(x, y, [80, 40, 10, 255]);
            }
        }
        doc.layers[0].pixels.set_pixel(5, 5, [0; 4]);
        doc.layers[0].pixels.set_pixel(14, 14, [0, 0, 0, 255]);
        let before = doc.layers[0].pixels.to_dense();
        let options = Options {
            finishing_bounds: Some([1, 1, 12, 12]),
            ..Options::default()
        };
        let report = inspect(&doc, &[doc.layers[0].id], &options, &AtomicBool::new(false)).unwrap();
        assert_eq!(report.counts, [1, 1, 1]);
        assert_eq!(report.candidates[0].bounds, [5, 5, 6, 6]);
        assert_eq!(before, doc.layers[0].pixels.to_dense());
    }

    #[test]
    fn diagonal_openings_and_strokes_are_connected_and_large_regions_not_fragmented() {
        let options = Options {
            hole_area: 2,
            speck_area: 2,
            ..Options::default()
        };
        let mut mask = vec![1; 25];
        for p in [0, 6, 12] {
            mask[p] = 0;
        }
        let report = inspect_mask(5, 5, &mut mask, &options, &AtomicBool::new(false)).unwrap();
        assert_eq!(report.counts, [2, 0, 0]);
        let mut mask = vec![0; 25];
        for p in [0, 6, 12, 18, 24] {
            mask[p] = 1;
        }
        let report = inspect_mask(5, 5, &mut mask, &options, &AtomicBool::new(false)).unwrap();
        assert_eq!(report.counts, [0, 0, 0]);
    }

    #[test]
    fn excluded_base_still_supplies_clipping_and_masks_are_respected() {
        let mut doc = Document::new(8, 8);
        doc.layers[0].pixels.set_pixel(2, 2, [0, 0, 0, 128]);
        let mut clip = crate::Layer::new(2, "clip", 8, 8);
        clip.clipping = true;
        clip.pixels.set_pixel(2, 2, [0, 0, 0, 255]);
        clip.pixels.set_pixel(3, 3, [0, 0, 0, 255]);
        doc.layers.push(clip);
        let values = alpha(&doc, &HashSet::from([2]), &AtomicBool::new(false)).unwrap();
        assert_eq!(values[18], 128);
        assert_eq!(values[27], 0);
        doc.layers[1].opacity = 0.5;
        assert_eq!(
            alpha(&doc, &HashSet::from([2]), &AtomicBool::new(false)).unwrap()[18],
            64
        );
        doc.layers[0].visible = false;
        assert_eq!(
            alpha(&doc, &HashSet::from([2]), &AtomicBool::new(false)).unwrap()[18],
            0
        );
    }

    #[test]
    fn separate_clipping_runs_do_not_inflate_finishing_check_coverage() {
        let mut doc = Document::new(1, 1);
        doc.layers.clear();
        for (index, (coverage, clipping)) in [(128, false), (255, true), (128, false), (255, true)]
            .into_iter()
            .enumerate()
        {
            let mut layer = crate::Layer::new(index as u64 + 1, "layer", 1, 1);
            layer.clipping = clipping;
            layer.pixels.set_pixel(0, 0, [0, 0, 0, coverage]);
            doc.layers.push(layer);
        }
        let cancel = AtomicBool::new(false);
        assert_eq!(alpha(&doc, &HashSet::from([4]), &cancel).unwrap(), [192]);
        let chosen = HashSet::from([1, 2, 3, 4]);
        assert_eq!(
            alpha(&doc, &chosen, &cancel).unwrap(),
            [crate::composite_transparent(&doc)[3]]
        );
        let options = Options {
            alpha_threshold: 200,
            ..Options::default()
        };
        assert_eq!(
            inspect(&doc, &[4], &options, &cancel).unwrap().counts,
            [0; 3]
        );
    }

    #[test]
    fn inspection_alpha_matches_the_existing_renderer_with_paper_groups_and_masks() {
        let mut doc = Document::new(8, 8);
        for y in 0..8 {
            for x in 0..8 {
                doc.layers[0].pixels.set_pixel(x, y, [255; 4]);
            }
        }
        let mut group = crate::Layer::new(2, "Group", 8, 8);
        group.kind = LayerKind::Folder;
        group.opacity = 0.6;
        let mut ink = crate::Layer::new(3, "Base", 8, 8);
        ink.parent_id = Some(2);
        ink.pixels.set_pixel(2, 2, [10, 20, 30, 128]);
        let mut clip = crate::Layer::new(4, "Clip", 8, 8);
        clip.parent_id = Some(2);
        clip.clipping = true;
        clip.pixels.set_pixel(2, 2, [0, 0, 0, 255]);
        clip.pixels.set_pixel(3, 3, [0, 0, 0, 255]);
        let mut mask = crate::TilePixels::new(8, 8);
        mask.ensure_tile_filled(0, 0, [255; 4]);
        mask.set_pixel(3, 3, [40; 4]);
        clip.mask = Some(mask);
        doc.layers.extend([group, ink, clip]);
        for paper_visible in [true, false] {
            for group_visible in [true, false] {
                doc.layers[0].visible = paper_visible;
                doc.layers[1].visible = group_visible;
                let chosen = doc
                    .layers
                    .iter()
                    .map(|layer| layer.id)
                    .collect::<HashSet<_>>();
                let values = alpha(&doc, &chosen, &AtomicBool::new(false)).unwrap();
                let rendered = crate::composite_transparent(&doc);
                assert!(
                    values
                        .iter()
                        .zip(rendered.chunks_exact(4))
                        .all(|(a, pixel)| *a == pixel[3])
                );
            }
        }
        doc.layers[1].visible = false;
        assert!(inspect(&doc, &[4], &Options::default(), &AtomicBool::new(false)).is_err());
    }
}
