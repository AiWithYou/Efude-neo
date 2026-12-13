<p align="center">
  <img src="assets/Efude_sub.png" alt="Efude logo" width="120">
</p>

<h1 align="center">Efude-neo</h1>

<p align="center">
  <b>An open-source painting and manga app for Windows, written in Rust.</b>
</p>

<p align="center">
  <a href="https://github.com/AiWithYou/Efude-neo/releases/latest"><b>Download</b></a> ·
  <a href="docs/USER_GUIDE.md">User Guide</a> ·
  <a href="CHANGELOG.md">Release history (Japanese)</a> ·
  <a href="README.md">日本語</a>
</p>

Efude-neo is a fork of [Efude by 852wa](https://github.com/852wa/Efude), with pressure-sensitive brushes, layer editing and manga tools. We thank the original project's author and contributors.

**Windows 10 or 11 (64-bit)** · [Portable ZIP](https://github.com/AiWithYou/Efude-neo/releases/download/v0.6.0/Efude-v0.6.0-windows-x64.zip) · [MSI installer](https://github.com/AiWithYou/Efude-neo/releases/download/v0.6.0/Efude-v0.6.0-windows-x64.msi) · [v0.6.0 release notes and SHA-256 hashes](https://github.com/AiWithYou/Efude-neo/releases/tag/v0.6.0)

## What's new in v0.6.0

| Task | How to do it |
| --- | --- |
| Set up layers in one step | Press **Ctrl+N** and choose **Color illustration**, **Manga**, **Background** or **Shadows and light**. In an existing drawing, use **Layer → Add layer set**. Undo the entire set with **Ctrl+Z**. |
| Make room for the canvas | Press **Tab** to hide the panels. Press it again to restore the layout. |
| Erase with the same brush texture | Press **Shift+X** to paint with transparency. Press it again to restore your colour. |
| Reduce redraws | Open **File → Preferences → Drawing display** to turn off brush samples, animated selection dashes or the stabilization guide individually. |
| Review missed spots | Open **Edit → Finishing check**, filter by type and use **Next** to zoom in. Skip intentional marks and choose **Restore view** when done. |

![Efude-neo with an illustration open on the canvas, with brush presets and tool settings on the left and colour controls and layers on the right.](docs/images/screenshot.png)

### Performance compared with v0.5.1

| Windows x64 measurements (medians) | v0.5.1 | v0.6.0 |
| --- | ---: | ---: |
| Memory just after startup, portable build | 339.91 MiB | 339.94 MiB |
| Finishing check on four layers of brush strokes | 91.6 ms | **52.5 ms** |
| Peak memory during a check on two 8,192 × 8,192 px layers with 16 matching dots | 333 MiB | **15 MiB** |

The four-layer check returned the same 120 findings in the same order, with matching types, bounds and areas. [Test conditions and more results (Japanese)](https://github.com/AiWithYou/Efude-neo/releases/tag/v0.6.0)

## Download and launch

- **[Portable ZIP](https://github.com/AiWithYou/Efude-neo/releases/download/v0.6.0/Efude-v0.6.0-windows-x64.zip)** — Extract the archive and run `efude.exe`.
- **[MSI installer](https://github.com/AiWithYou/Efude-neo/releases/download/v0.6.0/Efude-v0.6.0-windows-x64.msi)** — Follow the setup wizard. The product name appears as “Efude”.

The v0.6.0 executable and installer are unsigned. Windows may show a warning on first launch. Check the filenames and SHA-256 hashes on the [release page](https://github.com/AiWithYou/Efude-neo/releases/tag/v0.6.0). Pen tablets work through Windows Ink or WinTab.

> **Public test.** The `.efude` file format is unchanged from v0.5.1. Keep backups of important work while the app is in development.

## Start a drawing

The interface starts in Japanese. Select **English** from the **ヘルプ (Help)** menu to switch languages.

1. Under **File → New…** (Ctrl+N), choose the dimensions and a layer set, then select **Create**. **Color illustration** gives you separate layers for line art, light, shadows and flats.
2. Choose one of ten presets, such as Liner or Grain Pencil, in **Brush**. Set the colour in **Color** and the size (px) and brush opacity (%) in **Tool**, then draw on the canvas.
3. Press **Ctrl+S** to save an `.efude` document. On the first save, choose its location and name.
4. To share an image, use **File → Export…** and choose PNG or JPEG.

![New canvas dialog showing the Color illustration layer set](docs/images/new-canvas-en.png)

The `.efude` format keeps layers and Efude-specific document settings for later editing. Keep this document after exporting an image. PNG preserves transparency; JPEG uses a white background. Layered PSD is available for exchanging work with other apps, but does not preserve every Efude-specific setting.

Common controls with the default shortcuts:

| Action | Control |
| --- | --- |
| Undo / redo | Ctrl+Z / Ctrl+Y or Ctrl+Shift+Z |
| Zoom | Mouse wheel |
| Pan the canvas | Hold Space and drag |
| Fit the canvas to the view | Ctrl+0 |
| Hide or restore panels | Tab |
| Switch between the drawing colour and transparency | Shift+X |

See the [User Guide](docs/USER_GUIDE.md) and in-app Help for detailed steps and shortcuts.

## Features

Draw with pressure-sensitive pens, pencils and watercolours, stroke stabilization and colour mixing. Build up artwork with raster and vector layers, 14 blend modes, masks, rulers and symmetry rulers. Manga tools include panels, screentones, focus and speed lines, vertical text in speech balloons and batch PNG export for multi-page books. You can also open PNG, JPEG, BMP, GIF and PSD files and paint over them.

## Differences from original Efude

These additions and improvements cover the changes from the original Efude 0.1.0 (`fe7c6f7`) through Efude-neo 0.6.0.

| Task | What changed in Efude-neo |
| --- | --- |
| Set up a drawing | Choose a layer set on a new canvas or use **Layer → Add layer set** in an open document. Color illustration starts on Line art, above Flats, Shadows (Multiply at 40%) and Light (Screen at 60%). |
| Make room for the canvas | Press `Tab` to hide or restore panels. Use `Shift+X` to switch between transparency and the drawing colour with the same brush. In **Preferences → Drawing display** you can turn off brush samples, animated selection dashes and the stabilization guide individually. |
| Pick a colour | Choose hue on the outer ring and saturation and brightness in the inner square. Switch between RGB and HSV or enter a `#RRGGBB` value. Press `X` to swap the foreground and background swatches or `D` to reset them to black and white. The last 16 colours retain RGB independently of opacity. |
| Find a brush and vary its marks | Search by name or filter by category. Vary hue, saturation and brightness within a stroke, or turn the brush tip to follow the direction of the line. |
| Recolour without losing soft edges | Alpha lock preserves raster pixel opacity with CPU and GPU brushes, shapes, gradients, pastes, fills and filters. It blocks erasing, moving and transforming. Layer colour tints the artwork while preserving its original pixels. The tint appears in both CPU and GPU views and in PNG, JPEG and PSD exports. |
| Organize layers | Merge down (`Ctrl+E`), merge a folder, or copy the visible artwork to a new layer. Merges that could change the appearance prompt for confirmation, and editable balloons and panels are protected. Make a selection from opacity, including a folder’s contents. The toolbar stays above the scrolling list, thumbnails show tints and tones, and a right-click opens layer actions. Deleting all layers requires confirmation. |
| Draw shapes and gradients | Draw rectangles, rounded rectangles, ellipses, polygons and straight lines. Gradients can be linear, radial or reflected. |
| Crop and reshape | Crop to a dragged rectangle or to the selection bounds. Trimming transparent margins accounts for visible vector strokes. Balloons and their tails move with the crop. Cropping is disabled on manga pages with page settings to protect their layout. Drag the free-transform frame or the control points of a 4×4 mesh directly on the canvas. |
| Work on the canvas | The cursor shows brush diameter. Resize with `Ctrl+Alt+drag`, sample with `Alt+drag` and compare colours in the ring, or `Shift+click` to draw a straight line from the last endpoint. Rotate the view with `R+drag` and flip it horizontally with `H`. Read zoom and coordinates on the bottom status bar or click an action in History to return to that point. Canvas and paste previews adapt to display limits on documents up to 30,000 px per side. |
| Adjust colour and outlines | Seven additional filters cover Invert, Luminance to Opacity, Posterize, Threshold, Colour Balance, Gradient Map (with presets) and Outline. |
| Open and recover documents | PSD import handles masks and merged images more accurately. The app checks the ZIP or ZIP64 structure before loading an `.efude` document. Edited tabs get automatic recovery snapshots, even before their first save. |

### Guides, finishing checks and recording

- **Tracing guide** — Use **View → Tracing guide** to place an image below the drawing layers and adjust its opacity, position and scale. It is saved in the document and excluded from normal PNG, JPEG and PSD exports.
- **Finishing check** — Use **Edit → Finishing check…** to highlight transparent holes, isolated dots and artwork outside the finish area. Filter by kind and use **Previous** or **Next** to zoom in. **Restore view** returns to the original position and zoom. No pixels are changed.
- **Timelapse** — Use **Record → Start timelapse recording…** to capture the drawing process and export MP4 or MJPEG AVI. Choose whether to include the tracing guide before recording. MP4 export lets you set the total duration, final-image hold, video dimensions and fit mode.
- **Macros** — Record layer creation, duplication, naming, visibility, opacity and blend modes, edit their targets and steps, and replay them in another document. Replay is a single Undo step. Brush strokes and screen interactions are not recorded.

**MP4 export needs a separately installed FFmpeg build with `libx264`.** Select its executable in the export dialog or use FFmpeg on PATH. AVI export needs no FFmpeg. See the [User Guide](docs/USER_GUIDE.md#tracing-guide-timelapse-and-macros) for details.

<details>
<summary>Recording details and data locations</summary>

- MP4 duration is 1–600 seconds, including the final-image hold. Both MP4 and MJPEG AVI use 30 fps.
- JPEG frames remain after recording ends. Use **Record → Export video from previous recording…** to reuse them. If AVI exceeds 1.9 GB, use the JPEG frames instead.
- Macros saved in 0.3, including old macros you edit and save, cannot be read by 0.2. Old macros can still be opened in 0.3. Use **Save as another macro** to keep an old file for 0.2.

| Data | Location |
| --- | --- |
| Timelapse JPEG frames | `%LOCALAPPDATA%\Efude-neo\timelapse\` |
| Crash-recovery snapshots | `%LOCALAPPDATA%\Efude-neo\recovery\` |
| Macros | `%APPDATA%\Efude-neo\macros\` |

</details>

## Backups and recovery

Saved documents can be backed up periodically to a `.efude-backups` folder beside the document. Set the interval and number of generations in **File → Preferences…**.

Each changed tab, including an unsaved canvas, also gets a periodic recovery snapshot. After an unexpected exit, or through **File → Recover work…**, choose a thumbnail to restore it as a new, unsaved tab. The original document is not overwritten; save the restored work under a new name. A normal exit removes the current session's recovery snapshots.

## Help, changes and bug reports

- [User Guide](docs/USER_GUIDE.md): detailed instructions for each feature.
- [Release history](CHANGELOG.md): additions and fixes by version, in Japanese.
- [Bug reports and feature requests](https://github.com/AiWithYou/Efude-neo/issues): include the app version, Windows version, input method and steps to reproduce a problem.

## Build from source

<details>
<summary>Developer instructions and documentation</summary>

Requires Rust 1.95 or later. Run this from the repository root:

```powershell
cargo run -p efude-app --release
```

The workspace contains engine crates, the `efude` library, and the application (`efude-ui`, `efude-app`). File formats are described in [docs/spec](docs/spec). For release builds, see [docs/RELEASING.md](docs/RELEASING.md).

</details>

## License

- Engine and library crates: MIT OR Apache-2.0 ([MIT](LICENSE-MIT), [Apache-2.0](LICENSE-APACHE)).
- Application crates (`efude-ui`, `efude-app`) and assets: MPL-2.0 ([MPL-2.0](LICENSE-MPL)).
- Third-party notices: `THIRD_PARTY_NOTICES.txt` in each release, and [NOTICE](NOTICE).
- Name and logo: [trademark policy](TRADEMARKS.md).
