<!-- SPDX-FileCopyrightText: 2026 Hakoniwa -->
<!-- SPDX-FileCopyrightText: 2026 AiWithYou -->
<!-- SPDX-License-Identifier: MPL-2.0 -->

# Efude User Guide

Efude is an early Windows-first painting application. This guide covers the current prototype; some advanced brush and tablet behavior may vary by device.

## Install

Use the Windows MSI to install Efude through the setup wizard. The portable ZIP can be extracted to a folder and launched with `efude.exe`; it does not need a separate installer. Release downloads include license and third-party notice files.

## Start a drawing

1. Launch Efude and use **New** to create a canvas. Set its pixel dimensions and resolution.
   **File → Open** opens Efude documents, PSD files and images alike (it tells them apart by type). A PNG, JPEG, BMP, or GIF opens as a single raster layer and can then be saved as `.efude`.
2. Select a preset in Brush. Set Size and Brush opacity in Tool and choose a color in Color, then drag on the canvas to draw.
3. Use the layer panel on the right to add raster layers or folders, change visibility and opacity, reorder or lock layers, and edit masks.
   New layers go just above the selected one. Drag a layer by its row to move it: drop it on the upper or lower edge of another row to put it above or below, or on the middle of a folder row to put it inside that folder (on top of its contents). The picture always stacks in the order the panel shows, top row in front.
   **+ Vector Layer** adds a vector layer: its lines are kept as lines. Draw on it with the brush tools or the rulers (the line takes the colour, size, pressure and opacity of the brush). The eraser cuts away the parts of lines it touches, or with **Vector: erase whole lines it touches** in the tool panel removes each line it touches. Move and Transform move and scale the lines themselves (with a selection, the lines mostly inside it), and Delete or Cut erases the selected parts of the lines. Fill, filters, paste, blur, smudge and mesh transform need pixels: use **Rasterize** in the layer's settings to turn it into a raster layer first.
   Lines on a vector layer are kept as Bézier curves. With the **Control Points** tool (below Move), click a line to select it: its anchors appear as squares (corners as diamonds) with their handles as circles. Drag an anchor to move it, a handle to bend the curve (the opposite handle turns with it unless the anchor is a corner), or the line itself to move all of it. The tool panel changes the selected line's width and color and turns an anchor into a corner or back; Delete removes the selected anchor, or the line. Each change is one Undo step. Partial erasing and cutting split long lines where they cross the selection. Rounded line ends can remain visible across a gap narrower than the stroke.
4. Choose a selection tool before drawing when edits should affect only part of the image. Selection operations support replace, add, subtract, and intersect modes; feathering, expansion, and shrinking are available in the selection controls.

The in-app Help window describes the current shortcuts. Change tool shortcuts in File → Preferences → Shortcut Settings. Undo and redo include drawing and supported layer or selection edits.

## Layer sets

Under **File → New…**, choose a **Layer set**. The dialog starts with **Single layer** and remembers the last set you used to create a canvas. **Layer → Add layer set** inserts a set above the selected layer in the same folder. Undo immediately after adding a set to return to the layer or mask you were editing. Redo selects the starting layer of the set again. Each layer starts empty. You can rename, reorder and edit the layers independently.

| Set | Layers from bottom to top | Start on |
| --- | --- | --- |
| Color illustration | Flats, Shadows, Light, Line art | Line art |
| Manga | Solid black, Ink, White ink | Ink |
| Background | Distance, Middle ground, Foreground | Distance |
| Shadows and light | Shadows, Light | Shadows |

The Shadows layer uses Multiply at 40% opacity. The Light layer uses Screen at 60%. All other layers use Normal at 100%. The Manga set prepares drawing layers only. Use the Manga menu to create a page with trim and bleed.

When you record a set in a macro, each creation, name, blend mode and opacity change is a separate step. Efude skips the entire set if it would exceed 200 recorded steps or the canvas layer limit. The limit is 2,000 layers for most canvases, 1,953 at 8,192 × 8,192 px and 1,250 at 10,000 × 10,000 px. It also applies to image imports, macro playback and resizing the canvas.

## Brush and canvas controls

- Press **Tab** or choose **View → Hide panels** to give the canvas more room. The menu and document tabs stay available. Press Tab again to restore your layout. **Ctrl+Tab** still switches documents. Text fields keep Tab for moving between controls. The temporary view is reset on restart.
- **Shift+X** toggles transparent color so you can erase with the current brush tip. Press it again to paint with the same color.
- Under **File → Preferences → Drawing display**, you can switch off brush samples, moving selection dashes and the cyan stabilization guide separately. With samples off, the brush list shows more names and skips painting sample strokes. Static selection edges do not request animation frames.

- Freehand stabilization and pull distance do not alter a ruler’s constructed path.
- The ten starting presets are Liner, Grain Pencil, Flat Brush, Wet Watercolor, Airbrush, Edge Blur, Smudge, Eraser, Blender and Pixel Pen. Blur, smudge, eraser and blender samples show the effect on a painted edge.
- Brush settings include stabilization, pressure curves, size and opacity dynamics, taper, tip and grain controls, scatter, and wet-mixing parameters (bleed style and wet edge). Drag Wet Watercolor or Blender across painted colors to mix them. Enable Wet edge in Wet Watercolor to darken the rim when the pen lifts.
- In Color, set Color opacity in whole percentages. Open Color values for RGB, HSV or hex entry. Hue is in degrees, saturation and value in percent. Value is the largest sRGB channel, so 50% at zero saturation gives `#808080`. The checkerboard shows transparency in palette and recent colors. Recent colors holds the last 16 colors used for painting. Save swatches in Palette, or open Intermediate Color to mix the foreground and background. Eyedropper, Fill, Magic Wand and Color Range use the pixel under the pointer, even with grid snapping on. Clicks outside the paper are ignored. The eyedropper can sample the selected layer or a composite, according to its settings.
- **Transparent** (the checkerboard swatch in Color) paints with transparency: every brush, ruler and the fill tool then erase, in the brush's own shape, softness and texture. Picking any color, from the picker, sliders, palette or eyedropper, turns it off.
- Transparent parts of the picture show a checkerboard on screen, so a picture with a transparent background is easy to tell apart from white. Turn it off with **Checkerboard Behind Transparency** in the view settings. Exports are not affected: PNG and PSD keep their transparency.
- The canvas is shown exactly as stored: at 100% one document pixel is one screen pixel (whatever the Windows display scaling), zoomed in the pixels stay sharp squares, and zoomed out the picture is reduced smoothly so thin lines and tones do not break up. The view settings show the zoom in percent with 25–400% and Fit buttons.
- Zoom with the mouse wheel. Move the view with the pan tool, by holding Space, or by dragging with the middle mouse button, anywhere in the canvas area. Canvas rotation, horizontal or vertical mirroring, grid snapping, symmetry, and the navigator are available from the canvas and tool controls.
- Tools are on the left tool bar. The **Tool** panel (below Brush on the left) shows only the current tool's settings; choosing a tool brings it to the front, as does the "Tool" entry in the menu bar. View, grid, symmetry and sub view settings are under View → View, Grid and Symmetry….
- The pen, eraser, blur and smudge tools each keep their own brush with its own size and settings: switching tools switches brushes, so changes made to the eraser never change the pen. Clicking a preset selects the tool that draws with it. Selection constrains painting, erasing, and supported filters. Transform operations include scaling, rotation, and mesh warp.
- Tapping a tool shortcut key switches tools. Holding it switches only while it is held, and the previous tool comes back on release.
- Right-click a brush preset to duplicate, export, or delete it.
- **Brush Settings…** (in the brush panel, or right-click a preset) opens every setting of the brush in its own window. Its **Stroke feel** switch decides whether a line is reshaped after it is drawn (the tip preview, the end taper and the wet edge at pen-up); turned off, every part of the line is final the moment it appears. Every setting in this window belongs to that one brush. At the top are quick switches: stroke feel, **Wet edge**, **Pressure → size**, **Pressure → density**, and **Anti-aliasing** in four levels (None, Light, Normal, Strong; None gives hard pixel edges). The eraser no longer changes density with pressure by default.
- The brush pressure curve is a graph: drag its two points to shape it. A second curve for the whole application is in File → Preferences…; pen pressure passes through it first, then through the brush's own curve.
- Each brush has its own grain. The grain **Template** list offers four seamless textures (clouds, canvas weave, watercolor paper, chalk). **Grain position** is **Fixed to canvas** (the texture stays put like paper), **Fixed, turned each stroke** (fixed while you draw, but every new stroke turns it by a random angle so layered strokes do not repeat the same pattern), or **Follows the brush** (the texture moves with every dab, like a stamp).
- The selection outline is drawn as moving black-and-white dashes. Moving a selection with the move tool carries only the selected pixels: whatever it passes over or lands on stays where it is (the moved pixels are laid on top).
- Default tool keys are 1 Brush, 2 Rectangle Select, 3 Fill, 4 Eyedropper, 5 Move, 6 Pan, 7 Blur, 8 Smudge, 9 Ellipse Select and E Eraser. Use Q for Lasso, W for Polygon Select, M for Magic Wand, T for Color Range, G for Selection Brush and K for Quick Mask. Y, U, I and O select the line, ellipse, Bézier and perspective rulers. The bracket keys [ and ] decrease and increase brush size.
- Common shortcuts: Ctrl+A select all, Ctrl+D deselect, Ctrl+Shift+I invert selection, Ctrl+C / Ctrl+X / Ctrl+V copy, cut and paste (also images from other apps), Ctrl+Z undo, Ctrl+Y or Ctrl+Shift+Z redo, Ctrl+S save, Ctrl+Shift+S save as, Ctrl+N new, Ctrl+O open, Ctrl+W close tab, Ctrl+Tab next tab, Ctrl+Shift+Tab previous tab, Ctrl+Shift+N new layer, Ctrl+J duplicate layer.
- Select a preset in Brush, then set Size (px) and Brush opacity (%) in Tool. Rename a preset from its right-click menu or the **Name** field in Brush Settings. **Export Brush Set…** (brush panel, Import/Export) saves all presets in one `.efudebrushes` file; the app embeds `assets/brushes/default.efudebrushes` when built. **Add Default Brushes** adds the ten starting presets and keeps yours; **Restore Default Presets** replaces the presets.
- **Import Brush Set…** opens a review before changing your brushes. It adds brushes by default, skips identical content, and lets you rename a conflicting brush, keep the existing one, or replace it. Select individual brushes or choose to replace the entire set; check the counts before applying. **Undo last import** restores the previous set while keeping later size and selection changes. If you edited brush content afterward, restoration stops so that edit is preserved.
- Ctrl and + (on Japanese keyboards also Ctrl and the ";+" key, and the keypad +) zoom the canvas in, Ctrl − zooms out, Ctrl 0 fits it.
- Input logs keep freehand strokes for replay and comparison. Lines generated by the straight, ellipse, perspective and Bézier rulers are excluded.
- The initial layout keeps all ten presets above Tool on the left and Color above Layers on the right. Older saved layouts reset to this arrangement once.
- Grain images paint where they are black and leave white and transparent parts unpainted. **Invert** swaps the two; **Two levels** paints only on the marked parts (grain amount 1).
- Use **Pixel Pen** for a hard-edged line without anti-aliasing. Brush sizes go up to 1000 px for high-resolution pages.
- Each new or opened document gets its own tab above the canvas (an untouched blank canvas is reused). Click a tab to switch, × to close it (you are asked first if it has unsaved changes), + for a new canvas.
- Delete (or Backspace) clears the selected pixels, or the whole layer when nothing is selected; Enter completes a polygon selection and Esc cancels unfinished polygon or curve points. In paste preview, Enter places the image and Esc cancels. File → New… opens a dialog with size presets.
- Panels (layers, brushes, color, navigator, canvas size) can be dragged by their tabs to stack, split, or float them. The layout is remembered; View → Reset Layout restores the initial one.

## Editing tools and controls

- **Color.** Select the hue on the ring, then saturation and value in the inner square. Enter an exact color as `#RRGGBB` and press Enter or leave the field, or pick from the last 16 colors. `X` swaps the foreground and background colors. `D` sets them to black and white, respectively.
- **Layers.** The action bar stays at the top while the layer list scrolls. Click the image thumbnail to target the artwork or the mask thumbnail to edit coverage. Enable **α** to paint RGB within existing coverage, including soft edges. **Layer Color** tints the displayed layer while preserving its source pixels. **Merge Down** (`Ctrl+E`) combines the active layer with the one below. **Merge Folder** combines its contents. Both operations are unavailable if a clipped pixel needs an external base and the result would be an unclipped layer. **Select from opacity** uses pixel alpha as selection coverage. **Copy merged to new layer** creates a raster layer from the visible composite. **Layer → Delete all layers…** asks for confirmation and leaves one empty layer. Undo restores the layers. The blend selector contains 14 modes.
- **Brushes and tools.** Search presets by name or filter by category. Each brush can vary hue, saturation and brightness at each dab, and rotate the tip to follow the stroke.
- **Canvas.** A black and white outline shows the current brush diameter at canvas zoom. With Brush, Eraser, Fill, Gradient or Shape active, hold `Alt` and drag to sample a color. Its comparison ring shows the sampled and current foreground colors. Hold `Ctrl+Alt` and drag horizontally to change brush size. With the brush or eraser, `Shift+click` connects the previous stroke endpoint on the same layer to the clicked point. Hold `R` and drag to rotate the view. Add Shift to rotate in 15° steps. `H` flips the view horizontally. A tool assigned to X, D, H or R takes priority. Assigning a key to two tools disables it. The bar at the bottom left of the canvas shows zoom, rotation, flip, dimensions, pointer coordinates and the active layer. With a selection tool, `Shift` adds, `Ctrl` subtracts and `Shift+Ctrl` intersects.
- **Transform.** Press `Ctrl+T` and drag one of eight handles on the bounding box to scale, or the separate rotation handle to rotate. Hold Shift while dragging a corner to keep proportions or while rotating to use 15° steps. In mesh mode, drag any of the 16 points in the 4×4 grid on the canvas to preview the deformation. Both scale factors must be nonzero. Feathered pixels retain their opacity where they return to the same position.
- **Gradients, shapes and cropping.** Use **Gradient** (`F`) to drag out a linear, radial or reflected gradient. **Shape** (`S`) draws rectangles, rounded rectangles, ellipses, polygons or straight lines. Hold Alt after starting a shape drag to draw from its center. Shift constrains gradients and straight lines to 15° steps or locks other shapes to equal width and height. Use **Crop** (`C`) to frame the new canvas bounds. **Crop to selection** uses the selection bounds. **Trim transparency** removes transparent outer rows and columns. Press Enter to apply the crop or transform, or Esc to cancel.
- **History.** Open the History panel from View. It lists operation names in sequence. Click a row to undo or redo successive operations until the document reaches that point. Editing after undo starts a new continuation from the current position.

## Filters

- **Filter** menu: each item opens a window with its settings, a before/after preview of the part of the selected layer in view (at 100%), and **Apply**; the result applies to the selected layer (inside the selection, if any) and one Undo reverts it. While a filter, load or save is working a spinner shows over the canvas. Filters: **Blur** (Gaussian, Lens, Smooth that keeps edges, Motion with a direction; amount in pixels), **Sharpen** (amount and radius), **Reduce Noise**, **Tone Curve** (a smooth curve through five points), **Levels**, **Hue, Saturation, Brightness**, **Auto Levels**, **Color Grading** (15 looks with a strength), **Chromatic Aberration** (horizontal, vertical or diagonal, with an amount), **Mosaic**, **Add Noise** (color or monochrome), and **Line Width** (thicken or thin lines).
- Invert reverses tones. Luminance to opacity makes lighter areas more transparent. Posterize reduces the number of tone levels, and Threshold divides tones at a cutoff. Color Balance adjusts color casts, Gradient Map assigns gradient colors by tone, and Outline adds a border along the painted boundary.

## Manga pages

- **Manga → Page Setup…** creates a manga page from a preset (contest B5 at 600 dpi, doujinshi B5/A5, colour B5) or your own trim size, bleed, inner-frame margins, resolution, binding side, and left/right page. The bleed (red), trim (blue), inner frame (cyan), and crop marks are drawn as guides; **Show Guides** hides them.
- **New Panel (Inner Frame)** makes one panel over the inner frame; with a selection, **New Panel (Selection)** uses the selection's bounds. Each panel is a folder whose mask is the panel shape, with a drawing layer and a locked border layer, so anything drawn in it stays inside.
- The **Split Panel** tool (bottom of the tool bar) splits the panel under a line you drag across it, leaving the row or column gap. Nearly level or upright lines snap straight; Shift snaps to 45°. **Grid Split…** splits the selected panel into columns × rows, numbered from the reading start (right to left for right-bound books). **Borders and Gutters…** sets the border width and gaps.
- **Tone Fill…** adds a screentone layer over the selection, else the current panel, else the page, with a density, lines per inch, angle, dot shape (round, square, diamond, line, cross, noise), and colour. A tone layer's pixels are its density: paint or erase on it in grey to change where and how dark the dots are. Its settings can be changed at any time in the layer panel; **Layer to Tone** turns any layer into a tone. Tones are flattened to dots in PSD export.
- **Focus Lines…** and **Speed Lines…** draw effect lines in the current colour on a new layer, fitting the selection, current panel, or inner frame. Adjust count, centre, randomness, width, taper, and bundles, then **Redraw** or **New Arrangement**.
- **Balloons and text**: the Balloon tool (tool bar, bottom) drags out a speech balloon, or a click makes one sized to its text; the Text tool places plain text. The editor window takes the text (vertical or horizontal), font (any installed font), size in points, spacing, colours, the shape (ellipse, rounded box, cloud, spiky, none), outline width, fill, and tails. Drag a balloon to move it, its corner square to resize it, a tail's circle to move the tip; Ctrl-drag from a balloon pulls out a new tail. **Join Overlapping Balloon** puts two balloons on one layer so their outlines merge.
- **Books**: **Manga → Book (Pages)…** creates a folder of page files with the current page setup (sides alternate with the binding), or opens an existing `.efudebook`. It shows the pages as spreads (click one to open it in a tab), lets you add, reorder and remove pages, sets page numbers, and exports every page or spread as PNG: trim only, with bleed, or with crop marks; colour, grey, or black and white.
- Book export reviews unsaved pages in every open tab and existing PNGs. Choose either the current contents without saving the originals, or save all changed pages before export. Closed pages use their saved files. Confirm replacement of the listed PNGs. If a page or output changes after review, refresh the review. A save failure stops PNG export; a replacement failure restores earlier outputs where possible and reports the backup location if restoration fails.

## Save, export, and backups

- **File → Export…** writes PNG, JPEG or a layered PSD: choose the type in the save dialog (or type the extension). Preferences are at the bottom of the File menu; the interface language (日本語 / English) is in the Help menu.
- Save working documents as **`.efude`**. This format preserves editable layers, masks, and Efude-specific settings.
- Use **PSD** to exchange raster artwork. To keep editable layer colors and transparent pixel locks, save the original in `.efude`. PSD export reports which settings it omits. Unsupported PSD structures may be imported as the merged image with a warning.
- Export a transparent **PNG** or a white-background **JPEG** for flattened images.
- Efude can periodically back up a saved document. Configure the interval and number of generations in settings. Backups are stored in a `.efude-backups` folder beside the document.
- Every changed tab, including an unsaved canvas, also gets a separate crash-recovery snapshot at the configured backup interval. After an unexpected exit, the next launch shows thumbnails under **File → Recover work…**. Restored work opens as a new, unsaved tab; save it under a new name. A normal exit removes the current session's recovery snapshots. Recovery data is stored under `%LOCALAPPDATA%\Efude-neo\recovery\`.
- When working with layers, save to `.efude` regularly. Use PSD as an interchange format, not as the only copy of an editable Efude document.

## Finishing check

**Edit → Finishing check…** highlights small transparent holes, isolated marks and drawing outside the finishing area. Choose the layers or click **Use selected layer** to check the current layer or the layers inside a folder. The list follows the Layers panel from top to bottom. Hover over a long name to see it in full. Exclude opaque backgrounds when looking for holes. Choose the whole canvas, manga trim or a custom rectangle. Adjust the alpha threshold and maximum areas, then click **Check**.

Filter by kind to review up to 500 matches of each kind. **All** shows the first 500 matches across kinds. Click a row or use **Previous** and **Next** to zoom in. **Ignore** skips intentional marks or bleed. **Reset ignored** brings them back. **Restore view** returns to the center and zoom you had before visiting the first match. Closing the window stops the check and hides the highlights. The artwork and Undo history are unchanged. After editing, run the check again.

## Tracing guide, timelapse and macros

- **View → Tracing guide** imports an image beneath the artwork. Adjust its visibility, opacity, position and scale there. The guide is saved in `.efude` but excluded from ordinary PNG, JPEG and PSD exports.
- **Record → Start timelapse recording…** captures document content after edits. Choose **Include tracing guide in video** before starting; when OFF, every frame excludes the guide even while it stays visible in the editor. **Record → Export video…** writes MP4 or MJPEG AVI at 30 fps. The JPEG frames stay in `%LOCALAPPDATA%\Efude-neo\timelapse\`; **Export video from previous recording…** lets you reuse them. The editor window is never screen-captured.
- With the guide included, changing its opacity, position or visibility, including by undo or redo, updates the next frame. With it excluded, guide-only edits add no frames. Stopping recording or closing the tab captures the last change.
- MP4 uses H.264 and a duration of 1–600 seconds, including the final image hold. For example, 30 seconds with a 2-second hold gives 28 seconds of drawing and 2 seconds of the finished picture. Choose the size and either fit the whole picture with white margins or crop from the centre; check the preview before exporting. MP4 needs a separately installed FFmpeg with `libx264`: use FFmpeg on PATH or choose its executable in the export dialog. FFmpeg is not bundled. AVI needs no FFmpeg and uses the recording's dimensions at 30 fps; duration and cropping controls apply only to MP4. Export can be cancelled; a failed or cancelled export keeps any existing destination file.
- **Record → Start macro recording** records raster-layer creation, duplication, name, visibility, opacity and blend-mode changes. **Edit macro steps…** adds, removes, reorders and edits steps. Target the starting layer, the currently selected layer, a named layer, or a layer created by an earlier step. Check layer mappings before running; missing or duplicate names require a choice. One Undo reverses the whole replay, and a failed replay rolls back all its steps. Brush strokes and pointer movement are not macro steps.
- Old version 1 macros keep their original selection-based behaviour when opened. Saving a macro in 0.3 writes version 2, which 0.2 cannot read. To keep the old file for use in 0.2, choose **Save as another macro**. Macros are stored in `%APPDATA%\Efude-neo\macros\`.

## Input and troubleshooting

- Windows Ink is the default tablet input. WinTab is an optional runtime backend when a compatible driver is installed. Standard window input remains available as a fallback.
- If pressure or tilt is missing, check the selected input backend and the tablet driver's support. Restart Efude after changing tablet backend settings.
- If GPU compositing is unavailable or fails, Efude falls back to CPU compositing. Some tools and transformed canvas views currently use CPU processing and may be slower on large documents.
- **File → Preferences → Input diagnostics** shows tablet input. **Latency (This Session)** reports input-to-GPU-queue-completion measurements for the current session. It does not include display scan-out time, so it is not a complete measure of perceived pen-to-screen latency.

## License and source code

Efude is free software. The application (`efude-ui`, `efude-app`) is under the Mozilla Public License 2.0 (`LICENSE-MPL`), and the engine crates under MIT OR Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`). The libraries it uses are listed with their licenses in `THIRD_PARTY_NOTICES.txt`.

The Efude-neo source code is at https://github.com/AiWithYou/Efude-neo. It is derived from [852wa's Efude](https://github.com/852wa/Efude).

## ユーザーガイド

EfudeはWindowsを優先して開発している初期版のペイントソフトです。このガイドは現在の試作版の操作を説明します。高度なブラシやタブレットの挙動は機種によって異なる場合があります。

### インストール

Windows MSIを使うとセットアップウィザードからインストールできます。ポータブルZIPはフォルダーに展開して `efude.exe` を起動します。別途インストーラーは必要ありません。配布物にはライセンスとサードパーティ告知のファイルが含まれます。

### 描画を始める

1. Efudeを起動し、「新規」からキャンバスを作成します。ピクセル寸法と解像度を指定します。
   「ファイル → 開く」でEfude形式・PSD・画像のどれでも開けます（種類はファイルから自動で判断します）。PNG、JPEG、BMP、GIFは1枚のラスターレイヤーとして開き、`.efude`形式で保存できます。
2. ブラシパネルでプリセットを選び、ツールパネルでサイズとブラシ不透明度、カラーパネルで色を決めて、キャンバス上をドラッグして描きます。
3. 右のレイヤーパネルからラスターレイヤーやフォルダーを追加し、表示、不透明度、順序、ロック、マスクを操作します。
   新しいレイヤーは選択中のレイヤーのすぐ上に入ります。レイヤーの行をつかんでドラッグすると移動できます。ほかの行の上端・下端に落とすとその上・下へ、フォルダーの行の中ほどに落とすとそのフォルダーの中（中身のいちばん上）に入ります。キャンバスの重なり順は常にパネルの並びと同じで、上の行ほど手前です。
   「＋ベクター」でベクターレイヤーを追加します。描いた線を線のまま持つレイヤーで、ブラシツールや定規で描けます（線にはブラシの色・サイズ・筆圧・不透明度が使われます）。消しゴムは触れた部分だけ線を消し、ツールパネルの「ベクター: 触れた線をまるごと消す」をオンにすると触れた線を1本まるごと消します。移動・変形は線そのものを動かし、拡大縮小します（選択範囲があれば、大半がその中にある線だけ）。Deleteや切り取りは選択範囲内の線の部分を消します。塗りつぶし、フィルター、貼り付け、ぼかし・指先、メッシュ変形は画素が必要なため、レイヤー設定の「ラスタライズ」でラスターレイヤーにしてから使ってください。
   ベクターレイヤーの線はベジェ曲線として保持されます。「制御点」ツール（移動の下）で線をクリックすると選択され、アンカーが□（角は◇）、ハンドルが○で表示されます。アンカーをドラッグすると点が動き、ハンドルをドラッグすると曲がり方が変わります（角でないアンカーは反対側のハンドルも一緒に回ります）。線そのものをドラッグすると線全体が動きます。ツールパネルで選んだ線の太さ・色の変更、アンカーの角／なめらかの切り替えができ、Deleteで選んだアンカー（選んでいなければ線）を消します。どの操作も1回で取り消せます。
   部分消去・切り取りは、長い線でも選択範囲を横切る部分を切り分けます。残った線の端は丸いため、線幅より狭い切れ目には端の描画が残ることがあります。
4. 一部分だけ編集するときは、描画前に選択ツールで範囲を作ります。選択範囲には置換、追加、減算、交差のモードがあり、境界のぼかし、拡張、縮小もできます。

現在のショートカットはアプリ内のヘルプで確認できます。「ファイル → 環境設定 → ショートカット設定」から変更できます。X・D・H・R にツールを割り当てると、そのツールが優先されます。複数のツールに同じキーを割り当てると、そのキーは無効になります。取り消し／やり直しは描画と対応するレイヤー・選択範囲の編集に適用されます。

### レイヤーセット

「ファイル → 新規…」の「レイヤーセット」で、作業に合わせて空のレイヤーを用意できます。初期設定は「1枚」です。次回は最後に作成したセットが選ばれます。描きかけの作品には「レイヤー → レイヤーセットを追加」から、選択中のレイヤーと同じ階層のすぐ上に追加できます。各レイヤーの名前や重ね順は自由に変えられます。追加直後に Ctrl+Z を押すとセット全体が消え、元のレイヤーやマスクに戻ります。Ctrl+Y でやり直すと、再びセットの描き始めの層を選びます。

| セット | 下から上への重ね順 | 最初に描ける層 |
| --- | --- | --- |
| カラーイラスト | 下塗り、影、光、線画 | 線画 |
| 漫画 | ベタ、主線、ホワイト | 主線 |
| 背景 | 遠景、中景、近景 | 遠景 |
| 影と光 | 影、光 | 影 |

影は乗算で不透明度40%、光はスクリーンで60%、ほかは通常で100%です。「漫画」は描画用のレイヤーを用意します。仕上がり枠や断ち切りのある原稿を作るときは「漫画」メニューを使います。

マクロの記録中にセットを追加すると、レイヤーの作成、名前、合成モード、不透明度を個別の手順として記録します。マクロの上限（200手順）や原稿のレイヤー上限を超えるときは、セット全体の追加を見送ります。

レイヤーの上限は通常2,000枚です。大きな原稿では保存形式に合わせて少なくなり、8,192×8,192 pxで1,953枚、10,000×10,000 pxで1,250枚です。画像を新しいレイヤーに読み込むときや、マクロの実行、キャンバスサイズの変更にも同じ上限を使います。

### ブラシとキャンバス

- **Tab** または「表示 → パネルを隠す」で、メニューと作品タブを残してキャンバスを広く使えます。もう一度 Tab を押すと元の配置に戻ります。Ctrl+Tab は作品の切り替えです。文字入力中は Tab で入力欄を移動できます。再起動すると通常の配置で開きます。
- **Shift+X** で透明色に切り替えると、筆先の形や質感を保って消せます。もう一度押すと同じ色で描けます。
- 「ファイル → 環境設定… → 描画中の表示」で、ブラシの見本、選択範囲の破線の動き、手ブレ補正の水色のガイドを個別にオフにできます。見本をオフにすると試し描きの生成を省き、一覧に多くの名前が並びます。破線を止めると、線を動かすための定期的な再描画も止まります。

- 定規で指定した経路は、ブラシの手ブレ補正や紐引き距離にかかわらずその位置に描かれます。
- 初期ブラシは線画ペン・粒子鉛筆・平塗り筆・にじみ水彩・エアブラシ・境界ぼかし・指先伸ばし・消しゴム・色混ぜ・二値ペンの10本です。ぼかし・指先・消しゴム・色混ぜの見本では、下地に筆を通した効果を確認できます。
- 水彩と色混ぜは、塗った色から別の色へ引きずるとなめらかなグラデーションになります。筆圧が軽いほど少しずつ混ざります。「にじみ方」（ふんわり／ふつう／しっかり）で透明部分への薄まり方が、「にじみ縁」でペンを離したときに縁にたまる色の濃さが変わります。「にじみ水彩」で縁を濃くしたいときは、詳細設定の「にじみ縁」をオンにします。
- ブラシ設定には手ブレ補正、筆圧カーブ、サイズ・不透明度の入力反応、入り抜き、先端とグレイン、散布、ウェット混色があります。
- カラーパネルでは描画色の不透明度を整数の%で指定します。RGB・HSV・カラーコードで指定するときは「色の数値」を開きます。色相は度、彩度・明度は%で指定します。明度はsRGBの最大成分に対応し、彩度0%・明度50%なら `#808080` です。色見本の市松模様は透明度を示します。「最近使った色」には描画に使った直近16色が並び、「パレット」には残したい色を登録できます。描画色と背景色を混ぜるときは「中間色」を開きます。スポイトの「選択レイヤー」は着色・トーン適用前の元の画素を、「キャンバス」は着色・トーンを反映した表示色を拾います。
- スポイト・塗りつぶし・自動選択・色域選択は、グリッドの吸着がオンでもポインター直下の画素を使います。用紙の外を押しても反応しません。
- カラーパネルの市松模様の「透明色」をオンにすると透明色で描けます。どのブラシ・定規・塗りつぶしも、そのブラシの形・やわらかさ・質感のまま消す動作になります。色相リング・スライダー・パレット・スポイトで色を選ぶとオフに戻ります。
- 絵の透明な部分は画面上で市松模様（チェッカー）で表示されるので、背景が透明な絵と白い背景を見分けられます。表示設定の「透明部分を市松模様で表示」でオフにできます。書き出しには影響せず、PNGやPSDは透明のまま保存されます。
- キャンバスは保存されている画素のまま表示されます。100%では1ピクセルが画面の1ピクセルになり（Windowsの表示スケールに関係なく）、拡大するとピクセルはくっきりした四角のまま、縮小すると細い線やトーンが途切れないようになめらかに縮小されます。表示設定で倍率を％で確認でき、25〜400%と「全体」のボタンがあります。
- マウスホイールで拡大縮小します。表示位置は、手のひらツール、スペースキーを押しながらのドラッグ、中ボタンのドラッグで移動できます。キャンバスの外側からでも動かせます。キャンバスの回転・反転、グリッド吸着、対称定規、ナビゲーターも利用できます。
- ツールは左のツールバーにあります。「ツール」パネル（左側のブラシの下）には今のツールの設定だけが表示され、ツールを選ぶと前面に出ます（メニュー行の「ツール」からも出せます）。表示・グリッド・対称定規・サブビューの設定は「表示 → 表示・グリッド・対称定規…」にあります。
- ペン・消しゴム・ぼかし・指先の各ツールは、それぞれ自分のブラシ（サイズと設定を含む）を覚えています。ツールを切り替えるとブラシも切り替わるので、消しゴムの調整がペンに影響することはありません。プリセットをクリックすると、そのブラシで描くツールに切り替わります。選択範囲は描画、消去、対応フィルターの適用範囲を制限します。変形には拡大縮小、回転、メッシュ変形があります。
- ツールのショートカットキーは、一度押すとそのツールに切り替わります。押し続けている間だけ切り替え、離すと元のツールに戻ることもできます。
- ブラシプリセットを右クリックすると、複製・書き出し・削除ができます。
- ブラシパネルの「ブラシの詳細設定…」（またはプリセットの右クリック）で、そのブラシの全設定を別ウィンドウで調整できます。「書き味」の「描いたあとで線を整える」をオフにすると、線は描いたその場で確定し、先端の仮表示・終わりの入り抜き・ペンを離したときのにじみ縁によって、あとから線が変わることがなくなります。このウィンドウの設定はすべてそのブラシだけのものです。上部に「にじみ縁」「筆圧で太さ」「筆圧で濃さ」のオンオフと、アンチエイリアス4段階（なし／弱／中／強。なしはピクセルのくっきりした縁）があります。消しゴムは初期状態で筆圧による濃さの変化がありません。
- ブラシの筆圧カーブはグラフの2つの点をドラッグして調整します。アプリ全体の筆圧カーブは「ファイル → 環境設定…」にあり、ペンの筆圧はまずこちらを通ってから各ブラシのカーブに渡ります。
- グレインはブラシごとの設定です。「テンプレート」から継ぎ目のない4種類の模様（雲・布目・水彩紙・チョーク）を選べます。「グレインの位置」は「キャンバスに固定」（紙の目のように模様が動かない）、「固定・描くたびに回転」（描いている間は固定し、線を引くたびに模様の向きがランダムに変わるので重ね塗りで同じ模様が目立たない）、「ブラシに追従」（一打ごとに模様がブラシと動くスタンプ風）から選びます。
- 選択範囲の境界は白黒の動く破線で表示されます。移動ツールで選択範囲を動かすと、選んだ部分だけが移動し、通り道や移動先にある色は引きずられず、そのまま残ります（移動した部分がその上に重なります）。
- ツールの既定キーは 1 ブラシ、2 矩形選択、3 塗りつぶし、4 スポイト、5 移動、6 手のひら、7 ぼかし、8 指先、9 楕円選択、E 消しゴムです。Q は投げ縄、W は多角形選択、M は自動選択、T は色域選択、G は選択範囲ペン、K はクイックマスクです。Y・U・I・O で直線・楕円・ベジェ曲線・透視定規を選べます。[ と ] でブラシを細く・太くできます。
- 一般的なショートカット: Ctrl+A すべてを選択、Ctrl+D 選択解除、Ctrl+Shift+I 選択範囲を反転、Ctrl+C／Ctrl+X／Ctrl+V コピー・切り取り・貼り付け（他のアプリの画像も貼り付け可）、Ctrl+Z 取り消し、Ctrl+Y または Ctrl+Shift+Z やり直し、Ctrl+S 保存、Ctrl+Shift+S 別名で保存、Ctrl+N 新規、Ctrl+O 開く、Ctrl+W タブを閉じる、Ctrl+Tab 次のタブ、Ctrl+Shift+Tab 前のタブ、Ctrl+Shift+N 新規レイヤー、Ctrl+J レイヤーを複製。
- ブラシパネルでプリセットを選び、ツールパネルでサイズ（px）とブラシ不透明度（%）を調整します。名前はプリセットの右クリックメニューまたはブラシの詳細設定で変更できます。ブラシパネルの「読み書き」にある「ブラシセットを書き出し…」でプリセット一式を `.efudebrushes` ファイルに保存でき、ビルド時には `assets/brushes/default.efudebrushes` の内容が初期セットとして組み込まれます。「初期ブラシを追加」は今のブラシを残したまま初期ブラシ10本を追加します。「初期プリセットに戻す」はプリセットを置き換えます。
- 「ブラシセットを読み込み…」では適用前に確認します。初期動作は今のブラシへの追加で、同じ内容は省き、同名で内容が違う場合は別名で追加・今のものを残す・置換から選べます。個別に選ぶかセット全体を置き換えるかを指定し、本数を確認して適用します。「直前の取り込みを戻す」で元のセットに戻せます。後から変えたサイズ・選択は保ちますが、ブラシ内容を編集した場合はその編集を守るため復元を止めます。
- Ctrl＋＋（日本語キーボードでは Ctrl＋「;+」キー、テンキーの＋も可）で拡大、Ctrl＋−で縮小、Ctrl＋0で全体表示します。
- 入力ログには再生・比較に使うフリーハンドの筆跡を記録します。直線・楕円・パース・ベジェ定規の生成線は対象外です。
- 初期配置では、左に初期ブラシ10本とツール、右にカラーとレイヤーが上下に並びます。以前保存した配置は初回にこの配置に切り替わります。
- グレイン画像は、黒い所が塗られ、白と透明の所は塗られません。「反転」で入れ替え、「二値化」で判定のある所だけを塗ります（グレイン量は1になります）。
- 「二値ペン」はアンチエイリアスのない、縁がくっきりした線を描けます。ブラシサイズは高解像度の原稿向けに1000pxまで大きくできます。
- 新しいキャンバスや開いたファイルは、キャンバス上のタブに1つずつ開きます（何も描いていない新規キャンバスはそのまま使われます）。タブをクリックで切り替え、×で閉じます（保存していない変更があれば確認します）。＋で新規キャンバスを作ります。
- Delete（またはBackspace）キーで選択範囲の中を消去します。選択していないときはレイヤー全体を消去します。Enter で多角形選択を確定し、Esc で入力途中の多角形や曲線の点を取り消します。大きな画像も元の寸法で配置し、確定時に元の解像度で貼り付けます。貼り付けのプレビューでは Enter で確定、Esc で取り消します。「ファイル → 新規…」では用紙サイズを選んで新しいキャンバスを作れます。
- レイヤー、ブラシ、カラー、ナビゲーター、用紙の各パネルは、タブをドラッグして重ねる・分割する・別ウィンドウにすることができます。配置は保存され、「表示 → レイアウトを初期状態に戻す」で最初の配置に戻せます。

### 編集ツールと操作

- **カラー**　外側のリングで色相を、内側の四角で彩度と明度を選びます。`#RRGGBB` を入力して Enter またはフォーカス移動で色を確定したり、最近使った最大16色から再選択したりできます。`X` で描画色と背景色を入れ替え、`D` で描画色を黒、背景色を白に戻します。
- **レイヤー**　一覧をスクロールしても上部の操作バーは固定されます。画像サムネイルで絵を、マスクサムネイルでマスクを編集します。「α」で透明ピクセルをロックすると、半透明の縁も元の不透明度のまま塗り替えられます。αロックはラスターで使え、ブラシ・塗りつぶし・図形・グラデーション・貼り付け・フィルターで各画素のαを維持します。消去・切り取りによる消去・移動・変形は抑止します。ベクターとフォルダーではαロックを使えません。マスクを選択中は変形・フィルター・貼り付けを使えません。「レイヤーカラー」は元の画素を保って表示を着色します。`Ctrl+E` で下のレイヤーと結合し、「フォルダーを結合」で中身をまとめます。親の不透明度やマスク、合成モード、半透明の下地によって外観が変わる場合は、理由を確認してから結合します。クリッピングした画素が結合対象の外にある下地を使う場合は、下へ結合・フォルダーを結合のどちらも非クリッピング層への結合はできません。非表示フォルダーも、再表示したときの下地を考慮して判定します。結合によって上にあるクリッピング層の下地が変わる場合は確認画面が開きます。編集可能なフキダシとコマの所有レイヤーは先にラスタライズしてください。「不透明度から選択範囲を作成」は半透明も選択の強さに反映します。「表示レイヤーをコピー統合」は表示中の絵を新規ラスターレイヤーにまとめます。表示中の絵をまとめるには「レイヤー → 表示レイヤーを統合」を使います。「レイヤー → レイヤーをすべて削除…」で確認すると空のレイヤーが1枚残ります。取り消しで元に戻せます。合成モードは14種です。
- **ブラシとツール**　名前でプリセットを検索し、カテゴリで絞り込めます。ブラシごとに色相・彩度・明度のジッターを指定すると、一つのストロークでも筆跡に色の揺らぎが出ます。進行方向追従を有効にすると曲がりに沿って筆先が回転します。
- **キャンバス**　白と黒の二重リングが表示倍率に応じたブラシ径を示します。ブラシ・消しゴム・塗りつぶし・グラデーション・図形では `Alt`＋ドラッグで一時的に色を拾い、比較リングで採取色と現在の描画色を見比べられます。`Ctrl+Alt` を押しながら左右にドラッグするとサイズが変わります。ブラシ・消しゴムで `Shift+クリック` すると、同じレイヤーで直前に描いた線の終点からクリック位置まで直線を引きます。`R` 長押し＋ドラッグで表示を回転し（Shift を加えると15°刻み）、`H` で表示を左右反転します。キャンバス左下で倍率・回転・反転・用紙寸法・ポインター座標・選択レイヤー名を確認できます。選択ツールでは `Shift` で追加、`Ctrl` で減算、`Shift+Ctrl` で交差になります。
- **変形**　`Ctrl+T` でキャンバス上に変形枠を表示します。枠の8個のハンドルで拡縮し、回転ハンドルで角度を変えます。Shift を押すと、四隅では縦横比を保ち、回転時は15°刻みになります。メッシュ変形では4×4の16制御点を直接ドラッグし、変形結果をその場で確認できます。倍率が0の自由変形は確定できません。ぼかした選択境界では、同じ位置に戻る画素の透明度を保ちます。
- **グラデーション・図形・切り抜き**　グラデーション（`F`）は線形・放射・反射から選び、ドラッグで範囲を指定します。図形（`S`）は矩形・角丸矩形・楕円・多角形・直線に対応します。図形のドラッグ開始後に Alt を押すと中心から描けます。Shift を押すと、グラデーションと直線は15°刻み、ほかの図形は縦横同じ寸法になります。切り抜き（`C`）ではキャンバスに残す矩形を指定します。「選択範囲でトリミング」は選択範囲を囲む矩形まで、「透明余白をトリミング」は可視ベクターの線も含めて外周の透明な行・列を取り除くところまでキャンバスを縮めます。ページ設定付き漫画原稿では仕上がり・断ち切り・コマの座標を保つため切り抜けません。通常の文書ではフキダシとしっぽも新しい原点に合わせて移動します。切り抜きと変形は Enter で確定し、Esc で取り消します。
- **履歴**　「表示」から開くと、操作名が実行順に一列に並びます。行をクリックすると、その位置まで取り消しまたはやり直しを繰り返します。取り消した先で編集すると、その位置から新しい操作が続きます。

### フィルター

- 「フィルター」メニューの項目を選ぶと、その設定ウィンドウが開きます。表示中の場所を等倍で「適用前／適用後」でプレビューし、「適用」で選んでいるレイヤー（選択範囲があればその中）に適用します。元に戻す1回で戻せます。フィルターや読み込み・保存の処理中は、キャンバスの上に「処理中…」の表示が出ます。フィルター: ぼかし（ガウス・レンズ・輪郭を残すスムーズ・方向を指定する移動、量はpx）、シャープ（量と半径）、ノイズ除去、トーンカーブ（5つの点を通るなめらかな曲線）、レベル補正、色相・彩度・明度、自動レベル補正、カラーグレーディング（15種類と強さ）、色収差（横・縦・斜めと量）、モザイク、ノイズ（カラー・モノクロ）、線の太さ（太らせる・細らせる）。
- 「階調の反転」は明暗を反転し、「輝度を透明度に変換」は明るい部分ほど透明にします。ポスタリゼーションは階調数を減らし、二値化は指定した境目で明暗を分けます。カラーバランスでは色かぶりを調整し、グラデーションマップでは明暗に応じて色を割り当てます。「境界縁取り」は描画部分の境界に縁を付けます。

### 漫画原稿

- 「漫画 → 原稿の設定…」で、プリセット（投稿用B5 600dpi、同人誌B5／A5、カラーB5）または仕上がりサイズ・裁ち落とし・基本枠の余白・解像度・綴じ方向・左右ページを指定して漫画原稿を作ります。裁ち落とし（赤）、仕上がり（青）、基本枠（水色）、トンボがガイドとして表示されます。「ガイドを表示」で隠せます。
- 「コマ枠を作成（基本枠）」で基本枠いっぱいのコマを作ります。選択範囲があれば「コマ枠を作成（選択範囲）」でその範囲に作れます。コマはマスク付きのフォルダーで、中に作画レイヤーとロックされた枠線レイヤーが入ります。コマの中で描いたものはコマからはみ出しません。
- ツールバー下の「コマ分割」ツールでコマを横切るようにドラッグすると、その線でコマを分割し、上下・左右の間隔を空けます。ほぼ水平・垂直の線はまっすぐに、Shift を押すと45°刻みになります。「コマを等分割…」は選んでいるコマを横×縦に分け、読み始め側（右綴じなら右）から番号を付けます。「枠線と間隔…」で枠線の太さと間隔を変えられます。
- 「トーンを貼る…」で、選択範囲（なければ選んでいるコマ、なければページ全体）にトーンレイヤーを作ります。濃度、線数、角度、網点の形（円・四角・ひし形・線・十字・砂目）、色を選べます。トーンレイヤーの画素は濃度を表すので、グレーで描いたり消したりすると網点の範囲や濃さが変わります。設定はレイヤーパネルでいつでも変えられ、「レイヤーをトーンにする」で普通のレイヤーもトーンにできます。PSD書き出しでは網点として統合されます。
- 「集中線…」「流線…」は、選択範囲・選んでいるコマ・基本枠に合わせて、描画色で新しいレイヤーに効果線を描きます。本数、中心、乱れ、太さ、入り抜き、まとまりを調整して「描き直す」「配置を変える」を押します。
- 「フキダシ」ツール（ツールバー下）でドラッグするとフキダシを、クリックすると文字に合わせた大きさのフキダシを作ります。「テキスト」ツールは文字だけを置きます。編集ウィンドウでセリフ（縦書き・横書き）、フォント（パソコンに入っているフォント）、文字サイズ（pt）、行間・字間、色、形（楕円・角丸・雲・トゲ・なし）、線の太さ、塗り、しっぽを変えられます。フキダシをドラッグで移動、右下の□で大きさ、しっぽ先の○で向きを変えます。Ctrl+ドラッグでしっぽを追加します。「重なるフキダシとつなげる」で2つのフキダシを同じレイヤーにすると、線がつながります。
- 「漫画 → 作品（複数ページ）…」で、今の原稿の設定を使ってページのファイルをフォルダーにまとめて作ります（綴じ方向に合わせて左右ページが交互になります）。既存の `.efudebook` も開けます。見開きでページを一覧し（クリックでタブに開く）、ページの追加・並べ替え・外す、ノンブル（ページ番号）の設定、全ページまたは見開きのPNG書き出し（仕上がり・裁ち落としまで・トンボ付き、カラー・グレー・モノクロ2階調）ができます。
- 一括PNGの確認画面には、全タブの未保存ページと既存PNGを表示します。「現在の内容で書き出す（原稿は保存しない）」か「変更したページをすべて保存してから書き出す」を選びます。閉じたページは保存済みの原稿を使います。同名PNGは表示されたファイルの置き換えを確認してから出力します。確認後にページや出力が変わった場合は確認を更新してください。保存失敗時はPNGを出さず、置換失敗時は元の出力を復元します。復元できなかった場合は原本の退避先を知らせます。

### 保存、書き出し、自動バックアップ

- 「ファイル → 書き出し…」でPNG・JPEG・レイヤー付きPSDに書き出します。保存ダイアログでファイルの種類を選びます（拡張子を入力しても選べます）。環境設定はファイルメニューのいちばん下、表示言語（日本語／English）はヘルプメニューにあります。
- 編集データは **`.efude`** 形式で保存します。レイヤー、マスク、Efude固有の設定を保持します。
- ラスター画像の受け渡しには **PSD** を使えます。レイヤーカラーや透明ピクセルロックを後から編集するには、元の作品を `.efude` で保存してください。PSD書き出しではトーンとレイヤーカラーを各レイヤーの画素に焼き込み、同じ画素から統合画像を作ります。保持できない設定は書き出し時に表示されます。未対応構造を含むPSDは、警告を出して統合画像として読み込む場合があります。
- 透明部分を保つ **PNG**、または白背景の **JPEG** に書き出せます。
- 保存済みドキュメントは一定間隔で自動バックアップできます。設定で間隔と世代数を変更できます。バックアップはドキュメントと同じ場所の `.efude-backups` フォルダーに作成されます。
- 未保存のキャンバスも含め、変更のある各タブの復旧データを設定した間隔で別々に保存します。異常終了後の起動時にサムネイルが表示され、「ファイル → 作業の復旧…」からも選べます。復元した作品は未保存の新しいタブで開くので、別名で保存してください。正常終了時には、その実行中に作成した復旧データを削除します。保存先は `%LOCALAPPDATA%\Efude-neo\recovery\` です。
- レイヤーを含む作品は、`.efude` 形式で定期的に保存してください。編集データの唯一のコピーにPSDだけを使わないでください。

### 塗り残し・消し忘れチェック

「編集 → 塗り残し・消し忘れチェック…」で、小さな透明穴・孤立した点・仕上がり範囲外の描画を強調します。「選択中に合わせる」で、選択中のレイヤーやフォルダー内の描画レイヤーをまとめて指定できます。対象はレイヤーパネルと同じく上から順に並びます。長い名前はポインターを合わせると全文を読めます。透明穴を探すときは不透明な背景を対象から外してください。キャンバス全体・漫画の仕上がり枠・指定矩形から範囲を選び、透明とみなす値と穴・点の最大面積を調整して「チェック」を押します。

「すべて」では先頭500件まで、種類を選ぶとその種類の先頭500件までを確認できます。行を押すか「前へ」「次へ」で候補を拡大します。意図した点や塗り足しは「対象外」にすると飛ばせます。「対象外を戻す」で除外を解除し、「元の表示」で最初の候補に移る前の位置と倍率に戻ります。ウィンドウを閉じると検査と強調表示が止まります。作品の画素と取り消し履歴は変わりません。編集後はもう一度チェックしてください。

### 下絵ガイド・タイムラプス・マクロ

- 「表示 → 下絵ガイド」から画像を読み込むと、描画の下に表示されます。同じメニューで表示、不透明度、位置、倍率を調整できます。ガイドは `.efude` に保存されますが、通常のPNG・JPEG・PSD書き出しには入りません。
- 「記録 → タイムラプスの記録を開始…」では、開始前に「下絵ガイドを動画に含める」を選べます。OFFでも編集中は表示され、動画の全フレームからは除かれます。「記録 → 動画を書き出す…」でMP4またはMJPEG AVIを30fpsで作ります。連番JPEGは `%LOCALAPPDATA%\Efude-neo\timelapse\` に残り、「以前の記録から動画を書き出す…」で再利用できます。画面全体の録画はしません。
- ガイドを含めると、不透明度・位置・表示の変更やその取り消し・やり直しが次のフレームに反映されます。ガイドを含めない場合、ガイドだけの変更ではフレームは増えません。記録終了時やタブを閉じる際も、最後の変更が記録されます。
- MP4はH.264で、仕上がり時間は完成画像の静止時間を含めて1〜600秒です。30秒・静止2秒なら制作過程28秒と完成画像2秒になります。寸法と「全体を収める」（白い余白）／「中央で切り抜く」を選び、プレビューで確認して出力します。`libx264`を含むFFmpegを別途用意し、PATHにあるFFmpegを使うか書き出し画面で実行ファイルを指定します。FFmpegは同梱していません。AVIはFFmpeg不要で、記録時の寸法・30fpsで出力します。時間指定と切り抜きはMP4だけに適用します。変換は中止でき、失敗や中止では既存の出力を保持します。
- 「記録 → マクロの記録を開始」で、ラスターレイヤーの作成・複製、名前、表示、不透明度、合成モードを記録します。「マクロの手順を編集…」で手順の追加・削除・並べ替え・値の変更ができます。実行開始時のレイヤー、その時点の選択レイヤー、名前を指定したレイヤー、先行手順で作ったレイヤーを対象にできます。実行前に対応を確認し、対象不足や同名の場合はレイヤーを選びます。実行全体を1回の取り消しで戻せ、失敗時は全手順を戻します。ブラシの線やポインター操作は記録しません。
- 旧version 1マクロは従来の選択レイヤー依存の動作で読み込めます。0.3で保存するとversion 2になり、0.2では読めなくなります。旧ファイルを0.2用に残す場合は「別のマクロとして保存」を選んでください。保存先は `%APPDATA%\Efude-neo\macros\` です。

### 入力とトラブルシューティング

- タブレット入力はWindows Inkが標準です。対応ドライバーがある場合はWinTabも選択できます。通常のウィンドウ入力も代替として利用できます。
- 筆圧や傾きが反映されない場合は、入力方式とタブレットドライバーの対応状況を確認してください。入力方式を変更した後はEfudeを再起動してください。
- GPU合成が利用できない場合や失敗した場合、CPU合成に切り替わります。文書がテクスチャの寸法上限を超える場合は、画面に見える部分を合成し、ナビゲーターには縮小画像を表示します。一部のツールや変形表示中のキャンバスはCPUで処理され、大きな作品では遅くなることがあります。
- 「ファイル → 環境設定 → 入力診断」で入力状態を確認できます。「応答速度（このセッション）」は、現在のセッションにおける入力からGPUキュー完了までを計測します。画面走査表示時間は含まないため、体感上のペンから画面までの遅延すべてを表す値ではありません。

### ライセンスとソースコード

Efudeは自由ソフトウェアです。アプリ部分（`efude-ui`・`efude-app`）はMozilla Public License 2.0（`LICENSE-MPL`）、エンジン部分はMIT OR Apache-2.0（`LICENSE-MIT`・`LICENSE-APACHE`）です。使用しているライブラリとそのライセンスは `THIRD_PARTY_NOTICES.txt` にあります。

Efude-neoのソースコードは https://github.com/AiWithYou/Efude-neo で公開しています。[852wa氏のEfude](https://github.com/852wa/Efude)から派生したプロジェクトです。
