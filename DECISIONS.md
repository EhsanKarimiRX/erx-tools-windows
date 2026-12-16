# Decisions

Why the foundation looks the way it does. Newest decisions can be appended at
the bottom of their section.

## Framework and stack

- **Tauri 2 + React 19 + TypeScript (strict) + Vite.** Tauri gives a tiny,
  fast, native-window app with a Rust backend; React + TS is mainstream and
  well supported by the official template. WebView2 is preinstalled on
  Windows 10/11.
- **npm** as package manager; lockfiles (`package-lock.json`,
  `src-tauri/Cargo.lock`) are committed for reproducible builds.
- **No heavy dependencies.** Only runtime additions: `@tauri-apps/api`
  (bridge) and `lucide-react` (icons; ISC license, tree-shakes, bundled
  locally — no remote fonts or scripts). `thiserror` on the Rust side for
  the shared error type.
- **No router.** A state-based view switch in `App.tsx` (home ↔ one tool) is
  simpler and fully sufficient for a tile launcher; React Router would add
  complexity for zero benefit at this scale.
- **No state library.** Plain React state/hooks only.
- **ARM64-safe choices:** no native Node modules, no C dependencies; pure
  Rust crates + WebView2, so the later ARM64 NSIS build is not blocked.

## Structure

- **`src/tools/registry.ts` is the single source of tools.** The home screen
  is generated from it; adding a tool never touches the shell. Each entry is
  a typed `ToolDefinition` (id, name, description, icon, lazy `load`,
  `status`).
- **Tool isolation:** tools never import from each other; shared UI lives in
  `src/shared/` (`ToolLayout` today). Each tool is a folder under
  `src/tools/<id>/` with `index.tsx` exporting a default component.
- **Lazy loading:** `load: () => import("./<id>")` gives one Vite chunk per
  tool (verified in the build output); tool code is fetched only when the
  tool is opened. `ToolPage` wraps every tool in `Suspense` +
  `ErrorBoundary`.
- **`src/tools/_template/`** is a copyable starting point for new tools.
- **Rust mirrors the structure:** `src-tauri/src/tools/` holds one module per
  tool plus shared `error.rs` and `app_info.rs`. All commands are registered
  in the single `generate_handler!` list in `lib.rs` (a Tauri requirement) —
  one line per command.
- **Errors:** `ToolError` (thiserror) converts to a user-friendly English
  string for the frontend via its `Serialize` impl. Variants will grow as
  real tools land; internal details must never reach the UI.

## UI

- **Square tiles** (aspect-ratio 1/1) in a CSS grid with
  `repeat(auto-fill, minmax(160px, 1fr))` — scales from the minimum window
  size to maximized and to 30+ future tools (scrollable).
- **Tiles are native `<button>`s** — free keyboard accessibility (Tab,
  Enter, Space), `:focus-visible` outlines styled. "coming-soon" tiles are
  `disabled` (dimmed, unclickable).
- **Theme:** CSS variables in `src/styles/theme.css`;
  `prefers-color-scheme` follows Windows in System mode (default). Settings also offers
  Light and Dark overrides. System font stack (Segoe UI first); no remote fonts.
- **Tooltips:** tile `title` attribute carries the one-line description.

## Names and identity

- Display name / window title / productName: **ERX Tools for Windows**
- npm package + Rust crate: **erx-tools**
- Bundle identifier: **com.erxtools.windows** — valid reverse-DNS form
  (alphanumeric + periods, no hyphens, does not end in `.app`), confirmed
  against Tauri's identifier rules. Chosen once; never change it after
  release (install identity depends on it).
- GitHub repo: **erx-tools-windows** (public).

## Security

- **Strict CSP** in `tauri.conf.json` for release (`csp`): `'self'` only,
  `object-src 'none'`, `base-uri 'none'`, no `unsafe-inline`, no remote
  sources; `connect-src ipc: http://ipc.localhost` is the Tauri IPC
  requirement. Dev mode gets a separate, slightly wider `devCsp` (inline
  styles/scripts for Vite's HMR client, `data:` images, HMR websocket) —
  release builds never see it.
- **Least-privilege capabilities:** `src-tauri/capabilities/default.json`
  grants only `core:default` for the `main` window. No filesystem, shell,
  http, or opener permissions. Every future tool adds exactly what it needs
  and documents why.
- **Fully offline:** no network calls, telemetry, remote content, or web
  fonts. `get_app_info` reads name/version from the Tauri package info —
  the footer never hardcodes them.
- **Release hardening by default:** devtools are disabled in release Tauri
  builds unless explicitly enabled; `main.rs` keeps the
  `windows_subsystem = "windows"` attribute (no console window).
- **File access:** the UI never touches the file system; all file work goes
  through Rust commands (added per tool, with minimal permissions).

## Process

- **Checkpoints (1A scaffold, 1B frontend, 1C Rust + security + docs +
  git):** after each, the app runs and is committed — safe stopping points.
- **Checks gate:** `npm run build`, `cargo fmt --check`,
  `cargo clippy -- -D warnings` must pass before every commit.

## Dev environment

- **Vite dev server pinned to IPv4 `127.0.0.1`** (`vite.config.ts`). On this
  machine an OS-level setting makes Vite bind only to `[::1]` (IPv6), which
  the Tauri CLI's probe on `127.0.0.1` never sees, so `tauri dev` hangs until
  timeout. Pinning the host fixes it; do not "simplify" it away.

## Image Converter (Prompt 2)

- **Image decoding/encoding: `image` crate 0.25 with default features OFF**
  and only the needed format features enabled (`bmp gif jpeg png tiff webp`).
  Smaller binary and attack surface; all chosen codecs are pure Rust, so x64
  and ARM64 builds stay trivial.
- **WebP output is lossless-only in v1.** The pure-Rust WebP encoder
  (`image`/`image-webp`) implements only VP8L lossless. Real lossy WebP
  would require libwebp (C code) — extra build risk for ARM64 CI; deferred
  by decision of the owner. The UI labels the format "WebP (lossless)".
- **GIF output: skipped.** The pure-Rust GIF encoder is palette-based
  (256 colors), giving poor photo quality. GIF remains a supported INPUT.
- **Native file/folder dialogs via `tauri-plugin-dialog`, used only from
  Rust commands** (`blocking_pick_files` / `blocking_pick_folder`). The
  webview gets no dialog permission at all; capabilities stay
  `core:default`. No JS dialog package is installed.
- **Drag & drop uses Tauri's `onDragDropEvent`** (core webview API, covered
  by `core:default`): real absolute paths reach the frontend, which passes
  them to Rust for content-based inspection.
- **File format detection is content-based** (`ImageReader::with_guessed_format`),
  never extension-based; unsupported/damaged/oversized files are rejected
  with friendly reasons before conversion.
- **Limits (v1):** 200 files per batch (one `MAX_FILES` constant, UI and
  behavior), 256 MB per input file, 80 megapixels per image
  (decompression-bomb guard), enforced before decode; decoder limits
  follow in 2B.
- **Privacy by construction:** outputs are re-encoded from decoded pixels,
  so no EXIF/GPS/metadata survives; EXIF orientation is applied during
  conversion via `ImageDecoder::orientation()` +
  `DynamicImage::apply_orientation()` (image 0.25.8+).
- **First frames of animations come from the crate's animation API**
  (`AnimationDecoder::into_frames`, fully composited) for animated GIF and
  animated WebP alike — both decode in pure Rust; multi-page TIFF simply
  uses page 0 of the generic decode.
- **Outputs are encoded in memory, then written in one `fs::write`.** A
  failed conversion can never leave a partial output file.
- **Naming rules live in `naming.rs`:** `name.newext` → `name (1).newext`
  for collisions, `name-converted.ext` for same-format re-compression.
  Stems are sanitized against Windows-forbidden characters, trailing
  dots/spaces, reserved device names (CON, COM1…) and overlong names; the
  sanitized stem cannot contain path separators, so `Path::join` can never
  escape the chosen output folder. Unicode/Persian names pass through.
- **Limits are enforced at two points:** file size + header pixel count at
  inspection (before the batch), and a hard pixel guard + decoder
  allocation cap in the engine right before decode (decompression bombs).
- **Batch progress uses a Tauri 2 `Channel`** (`tauri::ipc::Channel`), the
  currently recommended mechanism for command → frontend streaming — no
  global event bus, no extra permissions. Events carry the list index, so
  the UI always shows results in list order regardless of completion order.
- **Worker pool is bounded at 4** (`min(CPU cores, 4)`): one image can
  decode into ~320 MB of pixels, so unbounded parallelism could exhaust
  memory; files are STARTED in list order via a shared atomic index.
- **Cancel is a managed `AtomicBool`** (`BatchState`, command
  `cancel_conversion`): workers stop pulling new files, running ones
  finish, unstarted files are reported as Skipped; outputs already written
  are kept. The flag is reset when a new batch starts.
- **"Open output folder" uses `tauri-plugin-opener` from the Rust side only**
  (`reveal_item_in_dir`, showing the output files selected in Explorer).
  Like the dialog plugin, the webview receives no opener permission;
  capabilities stay `core:default`.

## QR Code Generator (Prompt 3, so far)

- **QR matrix: `qrcodegen` 1.8** (Project Nayuki, MIT). The reference QR
  implementation: all 40 versions, all 4 EC levels, strict spec conformance,
  UTF-8 byte mode out of the box. Zero dependencies and pure Rust, so x64
  and ARM64 stay trivial. Last published 2022, but the library is the
  companion of the widely used multi-language QR-Code-generator project and
  is feature-complete for our needs.
- **Read-back decoder: `rqrr` 0.11 as a dev-dependency only.** An
  independent pure-Rust decoder proves the generated codes actually scan:
  tests render a PNG and assert the decoded text equals the input. It never
  enters the release binary. It reuses our exact `image` 0.25 — no version
  conflict.
- **PNG rendering will use `tiny-skia` 0.12** (checkpoint 3B): a pure-Rust
  2D rasterizer (~few hundred KB, ARM64-safe). We rasterize from the SAME
  geometry the SVG writer consumes, which avoids pulling in `resvg`
  (multi-MB SVG parser) while guaranteeing PNG and SVG match.
- **One SVG document is the single source of truth.** `generate_qr` returns
  the exact string `save_qr_svg` writes. The preview injects it into the
  DOM (`dangerouslySetInnerHTML`): safe because the markup is generated
  entirely in Rust from validated `#RRGGBB` colors and our own geometry —
  QR content never appears as text in the SVG (it lives in the module
  pattern; a test asserts the payload string is absent). CSP is unaffected:
  inline SVG elements are not affected by `script-src`, and the SVG uses
  presentation attributes, not inline styles. A one-word CSP addition
  (`img-src data:`) is only needed in 3C for the embedded logo preview.
- **The SVG has a `viewBox` but no width/height**, so it scales to the
  preview panel and to any viewer size; no size option applies to SVG
  export (PNG snapping comes in 3B).
- **No hairline seams:** sharp style merges every dark module into ONE path
  filled with the nonzero rule — a single fill region, so adjacent squares
  can never show AA gaps at any zoom. Rounded style reuses the same corner
  walker with per-corner radii: a corner is rounded only when BOTH
  orthogonal neighbors touching it are light, so touching dark modules keep
  straight shared edges and stay seamless.
- **Rounded finder eyes preserve scanability:** each 7×7 finder is drawn as
  a rounded outer ring (even-odd fill, 1-module stroke) plus a rounded 3×3
  center — the proportions scanners rely on are untouched; the read-back
  tests verify decoding.
- **Contrast threshold: 3.0:1** (WCAG contrast ratio). Below that, a
  non-blocking "hard to scan" warning appears. Additionally: a warning when
  the code is lighter than the background (inverted; some scanner apps
  refuse those) and when the background is transparent (result depends on
  the surface behind). All choices are unit-tested.
- **Colors are strictly `#RRGGBB`** (leading `#` required) — the same rule
  that keeps the SVG injection safe. The frontend adds a missing `#` on
  blur for convenience; Rust remains the authority.
- **Payload building lives in Rust**, not the frontend: the UI sends raw
  fields (`{kind: "text"|"website"|"wifi", ...}`) and Rust builds, escapes
  (Wi-Fi `\ ; , : "`), normalizes (`https://` added, http/https only) and
  validates. DTO shape tests pin the JSON contract so renames fail at test
  time, not at runtime.
- **"Too long" reports a real limit:** the longest prefix (in characters,
  multibyte-safe) that still fits at the selected level is computed by
  binary search and shown in the error and in the live counter.
- **Dialogs stay Rust-side** (`tauri-plugin-dialog`, already initialized):
  `save_qr_svg` opens the native Save As dialog with default name
  `qr-code.svg`; the webview gains no new permissions (capabilities remain
  `core:default`). Overwrite confirmation is the dialog's own, per spec.

- **PNG rendering: `tiny-skia` 0.12** (checkpoint 3B): pure-Rust rasterizer
  with anti-aliased path filling; ~1 MB of binary size, no system deps, so
  x64/ARM64 stay trivial. We rasterize from the same `Shape` list the SVG
  writer consumes — not from the SVG markup — guaranteeing both exports
  match without pulling in `resvg`.
- **PNG size snapping:** requested 256–4096 px is snapped DOWN to a whole
  number of pixels per module (`floor(requested/total) × total`), so every
  edge lands on exact pixel boundaries; the UI shows the exact size.
- **Rounded finder eyes are scan-tested, not just aesthetic:** with an
  independent decoder (rqrr) the outer-eye radius 1.5+ made LEVEL-L codes
  fail (format info around the eyes misread) at some render sizes, while
  other levels passed — a silent real-world scanning risk. Landed on outer
  1.25 / hole 0.25 / center 1.0, which decodes at every level × size ×
  content tested. The read-back suite now guards this permanently.
- **Wi-Fi password handling:** the password exists only in React state and
  in the Rust command's RAM (never logged, never written); it is cleared
  the moment the user leaves the Wi-Fi tab and when the tool unmounts. The
  payload is built and escaped entirely in Rust.
- **Website validation is deliberately permissive:** scheme detection via a
  letters-only prefix before the first `:` (so `example.com:8080/x` stays
  host:port), `https://` added when missing, whitespace/control chars and
  empty hosts rejected. No URL crate — a full RFC parser adds binary size
  for zero scanning benefit; QR scanners just open the string.
- **Logo loading reuses the Image Converter's hardening:** content-based
  format detection (a renamed .exe still fails), 10 MB file limit, 80 MP
  pixel guard, decoder allocation cap, EXIF orientation applied. SVG logos
  are rejected in v1 (XML parsing is a whole attack surface; PNG/JPEG/WebP
  cover the need).
- **The logo is normalized to a 512×512 transparent PNG** (aspect kept,
  centered, no cropping) exactly once, in Rust. The frontend only holds
  this prepared PNG; every generate/save call re-validates it (base64 →
  real PNG → exact canvas size) because the UI is never trusted.
- **Logo area handling:** modules fully inside the logo rectangle plus one
  module of padding are removed. No special background shape is needed:
  with a background the cleared area shows it, with a transparent
  background it stays transparent — both by construction. The logo is
  embedded in the SVG as a `data:image/png;base64` URL (files stay
  self-contained) and composited into the PNG at the same module
  coordinates, so both exports match.
- **Level H is forced with a logo** — twice: the UI locks the control at H
  when a logo is present, and Rust force-upgrades regardless of what
  arrives in the command. Removing the logo returns the level control to
  the user (UI default Q).
- **Logo size:** slider 10–20% of the QR width, default 15%; a
  non-blocking "close to the maximum" warning appears from 18%. Rust
  rejects fractions outside 5–20%.
- **CSP change (smallest possible):** `img-src` gained `data:`. Needed so
  the logo preview renders — the inline SVG references the logo by a
  data URL, and the logo thumbnail is a data-URL `<img>`. Nothing else
  widened: still no remote sources, no `unsafe-inline` for scripts/styles.
- **`base64` crate 0.22** added for the data URLs (pure Rust, tiny,
  ARM64-safe).
- **tiny-skia placement gotcha (for the record):** `draw_pixmap` applies
  its transform to the x/y position too; the logo position is therefore
  baked into the transform (scale then translate, drawn at the origin).
  The read-back test with a logo caught this — the misplaced logo covered
  a finder pattern and detection failed.

## Folder Icon Changer (Prompt 4)

### Icon design and color model

- **One geometry, two backends (like the QR tool):** `geometry.rs` builds
  an original 256×256 folder design — back panel with tab, larger front
  panel overlapping the lower part, rounded corners, subtle white
  top-highlight fade on the front panel. The SVG writer and the tiny-skia
  rasterizer both consume the same `Drawing`, so preview, SVG and .ico
  always match. All artwork is original; nothing was traced.
- **Color model: OKLab, not HSL.** The user picks ONE base color (the
  front panel). The back panel is derived in OKLab (Björn Ottosson's
  published reference formulas, public domain; correctness pinned by
  known-value and round-trip tests) because its L channel matches
  perceived lightness across hues. Back-panel rule: lightness ×0.76 for
  light colors, −0.10 for mid colors, +0.10 for near-black (L < 0.10,
  where darkening further is impossible). A minimum ΔL of 0.10 is
  enforced and tested for every preset and the pure black/white/saturated
  extremes. Hue is kept, chroma slightly muted (×0.9); out-of-gamut
  results are gamut-mapped by shrinking chroma toward neutral (binary
  search), never by per-channel clamping (which shifts hue).
- **Patterns** (vertical / horizontal stripes, checkerboard) live only on
  the front panel, clipped in SVG via `clipPath` and in tiny-skia via a
  `Mask` — verified against the actual tiny-skia 0.12.0 source
  (`Mask::fill_path` + `fill_path(..., Some(&mask))`); no resvg needed.
  Cells: bar width 4/6/9/13/18 px (5 steps) at canvas scale, stripes have
  an equal gap (period = 2 × width).
- **Pattern anti-noise rule (small sizes):** when the standard cell would
  shrink below 2 device pixels (frames ≤ 32 px with thin cells), the cell
  is widened to exactly 2 device pixels and the pattern is REGENERATED in
  canvas units for that frame, so bars stay crisp instead of dissolving
  into gray noise. The 256 frame and the large preview always use the
  standard cell.
- **HEX input accepts `#RGB` and `#RRGGBB`**; validation lives once in
  Rust (`Rgb::parse`), the TypeScript mirror never decides validity.
- **Pattern contrast hint** fires below WCAG 1.5:1 between pattern and
  base color — a decorative overlay stays visible below the QR tool's
  3.0 scannability threshold, but at 1.5 it melts into the panel.
  Non-blocking by design.

### ICO and rendering

- **No new crates.** The ICO container comes from the `image` crate's
  `ico` feature, which only enables `bmp`+`png` code paths that were
  already compiled in (verified in image 0.25.10's Cargo.toml). Frames
  16–128 px are 32bpp BITMAPINFOHEADER DIBs built here (bottom-up BGRA
  + 1bpp AND mask whose bits are set only where alpha = 0); the 256 px
  frame is PNG-compressed (explicitly allowed by the format, spec 4.1).
  Read-back tests decode the file through image's own independent
  ICO+BMP decoder, so builder and verifier are separate implementations.
- **Content-derived icon file name** (`erx-folder-icon-<8 hex>.ico`,
  FNV-1a of the .ico bytes): a changed color always produces a new file
  name, so Explorer's icon cache can never show a stale image. Same
  content → same name, making re-apply idempotent (tested byte-exactly).
- **ARM64:** `cargo check --target aarch64-pc-windows-msvc` PASSES
  (verified 2026-11-04 with windows-sys 0.61, tiny-skia 0.12, image
  0.25). Everything is pure Rust; no C dependencies.

### Applying and restoring (desktop.ini)

- **The icon path is RELATIVE** (`IconResource=<file name>,0`) so the
  icon survives moving/renaming/copying the folder. **Verified working by
  the owner on Windows 11 (2026-11-04): the icon stayed after rename and
  move.** No absolute-path fallback needed.
- **Shell refresh is targeted:** `SHChangeNotify` with UPDATEITEM on the
  folder + UPDATEDIR on the parent per folder — deliberately not the
  heavy global "association changed" broadcast. **Verified by the owner
  on Windows 11: the icon appears and changes without logoff or manual
  F5.**
- **desktop.ini is preserved byte-exactly** outside the one edited line:
  other sections/keys (InfoTip, LocalizedResourceName, [ViewState], …),
  per-line endings (CRLF/LF kept, even mixed), and the file encoding —
  UTF-16 LE with BOM, UTF-8 with/without BOM, or ANSI. ANSI is handled as
  latin-1, which round-trips every byte value exactly (edited lines are
  pure ASCII, so Windows-1252 content we keep survives unchanged). A
  file that cannot be decoded safely (broken UTF-16, duplicate
  [.ShellClassInfo] sections) is NEVER overwritten — the folder is
  marked Failed with a clear message (tested).
- **Encodings for NEW desktop.ini files:** UTF-8 without BOM — the
  content this tool writes is pure ASCII, which every Explorer version
  reads correctly.
- **Attributes:** desktop.ini and the .ico get Hidden + System (cleared
  before rewriting, set again after — replacing a Hidden+System file by
  rename would otherwise be refused by Windows). The folder gets the
  Read-only attribute (preserving its other attributes) because the Shell
  only processes desktop.ini on Read-only/System folders. Read-only on a
  folder does NOT make its contents read-only — it is a flag the Shell
  uses to look for desktop.ini. Verified in practice by the owner's
  tests (files inside stayed writable).
- **Safety:** writes go through temp-file-then-rename inside the same
  folder; every failure path rolls back exactly what it changed (icon
  file removed if newly created, folder attribute reverted if we added
  it). Only files matching `erx-folder-icon-<8 hex>.ico` are ever
  deleted — foreign .ico files and foreign desktop.ini keys survive both
  apply and restore (tested). Restore removes the IconResource key(s)
  (ours or foreign — "restore default" means the default icon), deletes
  only our .ico files, deletes a desktop.ini that has no `Key=Value`
  lines left and then clears the Read-only attribute.
- **No permission pre-check on inspect:** Windows offers no reliable
  non-writing way to test directory write access, so inspecting never
  writes; permission problems surface at apply time from the real error
  (PermissionDenied → "No permission to modify this folder."). The tool
  never asks for or uses admin rights.

### Folder eligibility (the final list — spec 4.3)

One data-driven function (`eligibility.rs`), environment from Windows
known-folder APIs (`SHGetKnownFolderPath`, so redirected locations are
honored), never hardcoded drive letters. Paths are resolved first
(canonicalize → strip the `\\?\` verbatim prefix → case-insensitive
component compare; trailing separators and `..` collapse during
canonicalize).

**Blocked** ("Icon change is not available for this folder." + reason):
1. Not an existing directory (files, missing paths, .zip files).
2. Drive roots (`C:\`, `C:`, `D:\`).
3. Protected system locations — everything under: the Windows directory,
   Program Files, Program Files (x86), and (as the first folder on any
   drive root, themselves and everything under them) $Recycle.Bin, System
   Volume Information, Recovery, Boot, Config.Msi, MSOCache, PerfLogs,
   Documents and Settings. Root ONLY: the ProgramData root, the Users
   root (their subfolders stay allowed, per spec).
4. Known user folders THEMSELVES (subfolders stay allowed): user profile
   root, Desktop, Documents, Downloads, Music, Pictures, Videos,
   Favorites, Links, Saved Games, Searches, Contacts, AppData (derived
   as RoamingAppData's parent), AppData\Roaming, AppData\Local, the
   OneDrive root — all from the known-folder API, so redirected
   locations (e.g. Documents moved to D:) are covered. Reason: Windows
   manages their desktop.ini itself.
5. Symlinks, junctions and mount points as the dropped folder
   (FILE_ATTRIBUTE_REPARSE_POINT).
6. Network locations: UNC paths (covers WebDAV's `@SSL`/`DavWWWRoot`
   forms) and mapped drives reported DRIVE_REMOTE by GetDriveTypeW.
7. Paths whose icon file would exceed 259 UTF-16 units (MAX_PATH − NUL;
   the Shell parses desktop.ini IconResource without long-path
   awareness): folder path + separator + the 28-character icon file name.

**Allowed with warning** (non-blocking): folders inside OneDrive (known
folder `FOLDERID_SkyDrive` plus the OneDrive/OneDriveConsumer/
OneDriveCommercial env vars). Reason: sync clients may skip or reset
hidden system files such as desktop.ini.

**Unverified / known limits:**
- Other cloud providers (Dropbox, Google Drive, …) are not detected —
  they have no known-folder ID and no standard env var. They simply get
  no warning; whether their clients keep desktop.ini is unverified.
- Windows 10 was NOT tested (no device available). The mechanisms used
  (desktop.ini, SHGetKnownFolderPath, SHChangeNotify) are documented as
  available since Vista/Windows 7, but nothing was verified on Windows 10.

### Batch processing

- **Sequential, never parallel** (spec 4.4) — unlike the Image
  Converter's worker pool, folder operations touch the Shell and must
  notify in order.
- **Hard cap 100 folders** (`MAX_BATCH`), enforced in Rust by the batch
  commands and mirrored in the UI list; tested with a real 100-folder
  apply+restore loop.
- **Per-folder results** (Applied / Restored / Skipped / Failed + reason)
  stream through a Tauri Channel; eligibility is re-checked right before
  each folder (blocked → Skipped, not Failed). One failing folder never
  stops the batch. Cancel skips the remaining folders.

### UI

- **Live previews from the exact .ico data:** the small 16/32/48 px
  previews are PNG data URLs rendered by the same rasterizer that builds
  the .ico frames — what the UI shows at small sizes IS the icon data.
  The large preview is the SVG (identical geometry, 256 design).
- **The pattern color control is disabled while the pattern is off**, so
  its state can never be invalid when needed.
- **No new Tauri permissions:** dialogs open from Rust (the dialog
  plugin was already present for earlier tools); the capability file is
  unchanged. The command list grew only by Folder Icon commands; the
  unused single-folder apply/restore commands from the 4B test phase were
  removed again (minimal command surface).

## Folder Icon refresh fixes (Prompt 4.1, Part A)

### A0 — what the code did BEFORE (recorded from the code, not memory)

Write order per applied folder (`apply_icon` before 4.1-A1):

1. Eligibility re-check.
2. Build the .ico bytes, derive the content-hash file name.
3. **The folder's Read-only attribute was set FIRST** (preserving other
   attributes), before any file was touched.
4. The .ico was written (target attributes cleared, temp+rename, then
   Hidden+System set immediately on the new file).
5. desktop.ini was read, parsed (never overwritten when unreadable),
   edited and written the same way.
6. Previous ERX icon files (older hashes) were deleted.
7. Notification: `SHCNE_UPDATEITEM` for the folder and `SHCNE_UPDATEDIR`
   for its parent, both with `SHCNF_PATHW`, **without** `SHCNF_FLUSH`,
   **without** a PIDL form, **without** `SHCNE_ATTRIBUTES`, **without**
   an UPDATEDIR for the folder itself, and **without** any retry.

`restore_icon` notified with the same weak pair.

Owner's evidence on Windows 11: the on-disk state was always correct and
F5 always showed the right icon, but the new icon often appeared only
after the NEXT Apply "pushed" it — a view-update race, not a data problem.

### A1 — write order AFTER

`.ico` written → desktop.ini written → attributes on BOTH files
(Hidden + System) → **the folder's Read-only attribute LAST** (preserving
others) → all handles closed (std fs closes on drop; nothing is held) →
notification. Writes go through temp+rename inside the folder; on any
failure after the first write the previous desktop.ini is put back
byte-exactly (or deleted if none) and our icon files are removed — the
folder attribute needs no revert because it is set last.

### A2 — per-folder notification AFTER

Per folder, after the last file operation: `SHCNE_UPDATEITEM`,
`SHCNE_ATTRIBUTES`, `SHCNE_UPDATEDIR` for the folder and
`SHCNE_UPDATEDIR` for its parent — **each event in both forms**:
`SHCNF_PATHW` (path) and `SHCNF_IDLIST` (PIDL from `SHParseDisplayName`;
freed with `ILFree`), all with `SHCNF_FLUSH`. Flag check against the
current SHChangeNotify documentation and windows-sys 0.61: the PIDL form
is `SHCNF_IDLIST` (0) — **there is no `SHCNF_PIDW` in the current flag
set** (the docs list IDLIST/PATHA/PRINTERA/PATHW/PRINTERW + FLUSH
0x1000 / FLUSHNOWAIT 0x3000). `SHParseDisplayName` is used for the PIDLs.

### A3 — deferred retry

The same notification set is sent again `DEFERRED_NOTIFY_DELAY_MS = 300`
ms later by a dedicated worker thread (`notification.rs`): pushing a job
never blocks the UI or the batch loop, the queue is bounded
(`DEFERRED_QUEUE_CAP = 64`, oldest dropped, duplicates for the same path
coalesced), and the thread is a daemon — the process exiting (app close)
stops it. Nothing is kept alive across app restarts; no icon-cache files
are touched and explorer.exe is never killed.

### A4 — global broadcast per batch

After a WHOLE batch finishes (apply or restore) ONE
`SHCNE_ASSOCCHANGED` with `SHCNF_IDLIST | SHCNF_FLUSH` is sent — never
per folder. It makes every Explorer window rebuild its icon
associations; a brief flicker in open Explorer windows is possible and
expected.

### A5 — on-demand refresh

The "Refresh icons" button sends the same global broadcast on demand
(command `folder_icon_refresh_icons`). It is available even with an
empty list, for folders customized before this fix.

### What each strategy is for (A6 summary)

1. Immediate per-folder set (UPDATEITEM + ATTRIBUTES + UPDATEDIR on the
   folder, UPDATEDIR on the parent; path + PIDL forms; flush) — tells the
   Shell this specific item changed and refreshes the views showing it.
2. Deferred retry after 300 ms — second chance for views that miss the
   first notification while the folder's Read-only attribute changes
   (the race the owner observed).
3. One global ASSOCCHANGED per batch / on demand — the heavy hammer:
   rebuilds associations everywhere; last resort, so it is never per
   folder.

The content-derived icon file name stays as-is: different content →
different name, so the icon cache cannot show stale bytes (spec 4.1-A6
declines a nonce unless evidence shows a stale-cache problem — it does
not; the owner's evidence pointed at view refresh, not cache).

### Honest limits

Whether the combination is enough on every machine/view cannot be proven
from code: the owner's refresh table (docs/folder-icon-manual-checklist.md)
decides. If some rows still need F5, the next escalation would be (in
order): a longer/multiple deferred retries (e.g. 300 ms + 1.5 s), sending
`SHCNE_RENAMEFOLDER` (renaming a folder in place), or SHCNE_ASSOCCHANGED
per folder — the last one is exactly what the Refresh button already
covers manually.

### Folder icon cell fill (Prompt 4.1, Part B)

- **B1 — measured BEFORE:** the opaque bounding box of our rendered icon
  was 208×156 px on the 256 canvas (81.25% width, 60.9% height; 24 px
  side margins, 50 px top/bottom) — visibly smaller than Windows' own
  folder glyphs, which fill the cell far more. (Measured programmatically
  by rendering each .ico size and scanning alpha > 0; the owner's
  screenshot at C:\dev\size-compare.png told the same story.)
- **B2 — AFTER:** the artwork is rescaled to **248 × 186 px** (a uniform
  ×1.1923; the 4:3 folder aspect is kept) = **96.875% of the canvas
  width**, side margins 4 px. Placement: **vertically centered** (35 px
  top and bottom clearance) — Windows' own folder glyphs sit optically
  centered in their cell, and with our wider-than-tall shape centering
  keeps the tab from crowding the cell's top edge at 16 px, where the
  whole folder is ~15 px wide and a 1 px placement difference is
  imperceptible. Corner radii and the tab slope were scaled with the
  artwork (PANEL_RADIUS 14 → 17), so tab, corners and highlight are not
  clipped — pinned by tests (exact 256 bbox 4..251 × 35..220; tab top
  edge drawn; corner arc shows anti-aliased partial pixels).
- **B3 — native rendering with pixel snapping:** every .ico frame is
  rendered from the vector geometry at its own size (never downscaled
  from 256 — that was already true); additionally every path point is
  now snapped to the integer device grid after scaling (`device_path`),
  so panel edges land exactly on pixel boundaries and small sizes stay
  crisp. The 256 frame is unaffected (scale 1 snaps to the design's own
  integer grid). A checkerboard quirk this exposed: the last row/column
  of checker cells now clamp to the panel edge instead of overhanging
  the canvas (cell sizes 13/18 do not divide 248 evenly).
- **B4 — one geometry:** preview SVG and all .ico frames still come from
  the same `Drawing` (both consume `IconParams::drawing*()`), so preview,
  .ico and Explorer agree. The small 16/32/48 px previews remain the
  exact .ico frame bitmaps.
- **B5 — measured AFTER (opaque bbox incl. anti-aliased edge pixels):**
  16 px → 16×12 (margins 0), 24 → 24×18 (0), 32 → 32×24 (0), 48 → 48×36
  (0), 64 → 62×48 (1), 128 → 124×94 (2), 256 → 248×186 (4). Tests assert
  ≥95% width at every size, ≤1 px side margin at 16/24/32, the 248:186
  aspect (±1 px + 3% snapping tolerance), bbox strictly inside the
  canvas, and the exact 256 bbox. Pattern and color behavior unchanged:
  patterns still clip to the front panel (a new test pins the bar/gap
  pixels at 16 and 256 with the snapped geometry), extreme colors keep
  the minimum panel lightness difference (tests untouched and passing).
- **B6 — existing icons:** folders already customized keep their old
  (smaller) look until re-applied — the on-disk .ico is only replaced
  when the user applies again, and the new content automatically gets a
  new file name, so no stale cache is possible.

## Folder Icon: diagnosis "icons do not appear while folders are in the list" (Prompt 4.2)

### Conclusion first (spec 4.2-A5)

**[CORRECTED 2026-11-05: this explanation did not hold up - see
"Icon refresh investigation (final)" below. The intermediate-state fix
(ReplaceFileW) is still a good hardening and was kept, but it was not
the root cause, and the visible delay remained.]**

At the time this diagnosis was written it read: **H2 is confirmed:
Explorer was observing broken intermediate states of desktop.ini. H1 is
NOT confirmed: a full handle/lock audit found nothing held open by our
code.** During a re-apply on a folder that already had a
custom icon, the OLD desktop.ini had its Hidden+System attributes CLEARED
first (needed for the rename-replace), and the renamed-in file lacked its
final attributes until a moment later. The folder itself was still
Read-only from the previous apply, so Explorer kept consulting
desktop.ini and could read it exactly during that window - where a
desktop.ini without Hidden+System is ignored by the Shell. That evaluates
the folder to the DEFAULT icon and the negative result sticks. This
explains every reported symptom: only previously-customized folders
flashed to default (first-apply folders are not Read-only mid-sequence,
so the Shell never consults desktop.ini during it), a later batch's
ASSOCCHANGED re-read everything and "pushed" the earlier folders'
refresh, and the on-disk state was always correct afterwards.

### A1 - handle and lifetime audit (what was found: nothing held)

Every filesystem access in the Folder Icon backend is a short-lived
`std::fs` call: read, write, rename (MoveFileExW REPLACE_EXISTING),
read_dir, canonicalize, Get/SetFileAttributesW. All of them open and
close their handle within the call; std fs opens with
FILE_SHARE_READ|WRITE|DELETE. **No handle, File, or directory reference
is stored anywhere**: no Tauri managed state beyond the batch cancel
flag (an AtomicBool), no struct fields, no statics, no worker threads or
channels holding paths-with-handles (the deferred-notification queue
holds only `PathBuf`s and opens nothing itself), no watchers (no notify
crate, no ReadDirectoryChangesW). Temp files (`.erx-tmp`) are deleted on
every failure path; on success the temp BECOMES the target (no leftover).
The rollback's "previous desktop.ini" lives only as bytes in memory
inside the apply call. Inspect calls (on add, per row) are stateless
Rust: GetFileAttributesW + canonicalize, everything closed on return.
The frontend list rows hold only path strings, status enums and
timestamps - no thumbnails, no open-folder calls, nothing that touches
the folder while it sits in the list; the shared DropZone only forwards
drag-drop path strings. The WebView2 process receives path strings only
(drag-drop payload, dialog results) - it has nothing to hold file
handles with.

### A2 - lock probe (evidence)

`probe.rs` (spec 4.2-A2): exclusive open with share mode 0
(ERROR_SHARING_VIOLATION detection), a rename-the-folder-and-back probe,
and a Restart Manager listing (RmStartSession/RmRegisterResources/
RmGetList/RmEndSession, verified against windows-sys 0.61 and the
official docs). Results:

- Automated test `nothing_holds_the_files_after_apply`: after a real
  apply, desktop.ini, the .ico and the folder are all exclusive-openable
  and the folder is renamable back and forth - **nothing in our process
  holds anything** (H1 false for erxtools.exe).
- The dev-only command `folder_icon_debug_probe` (registered only in
  debug builds) exposes the same probe plus the Restart Manager list to
  the real UI flow; the owner can verify with Resource Monitor too
  (manual row 8). RM listing from inside a test could only see the test
  process anyway; the exclusive-open probe already covers "any process".

### A3 - event timeline (trace before the fix)

Dev-only tracing (`trace()`, ERX_FOLDER_ICON_TRACE=1 in debug builds,
elapsed milliseconds, no user data). Re-apply on a folder with an
existing custom icon, BEFORE the fix:

```
write: target attrs CLEARED (intermediate state begins)   <- desktop.ini visible/non-system
write: rename done (target still lacks final attrs)        <- new content, still non-system
apply: ini attrs set (desktop.ini final)                   <- final state, ~1ms later
```

Two observable windows exist where a Read-only folder's desktop.ini
lacks Hidden+System (and one moment where it is replaced by a
not-yet-hidden file). Explorer's change-notification processing is
asynchronous - it can read milliseconds later, but it reacts to the
events those steps emit and caches what it saw. After the fix:

```
write: ReplaceFileW done (attrs intact throughout)   <- single atomic swap, never non-system
apply: files final (desktop.ini hidden+system throughout)
```

The new sequence: .ico (new content-derived name) written final ->
desktop.ini temp written + given final attributes -> ReplaceFileW swaps
content atomically -> folder attribute (no-op on re-apply) -> old .ico
deleted (state already final) -> verified read-back -> notify. At NO
moment is desktop.ini missing, non-hidden/system, empty or partial, and
every intermediate state a watcher can observe is a VALID custom-icon
state (either the old or the new icon).

### B - fixes implemented (spec 4.2-B1..B5)

- **B2 (the fix):** `replace_file` no longer clears the target's
  attributes and never delete-then-creates. It writes the temp file, sets
  Hidden+System on the TEMP, and swaps it in with `ReplaceFileW`
  (REPLACEFILE_IGNORE_MERGE_ERRORS; docs-verified 2026-11-04: it merges
  the replaced file's attributes onto the replacement and handles the
  target without pre-clearing). New targets use a plain rename. The .ico
  always uses a content-derived name, so a color change never overwrites.
- **Skip-identical:** when the .ico or desktop.ini already holds exactly
  the final bytes with final attributes, nothing is written at all - a
  same-color re-apply produces zero file-system writes (tested: modified
  times unchanged).
- **B3:** notifications remain strictly after everything is finished
  (all handles closed before the notify); the 300 ms deferred retry from
  4.1 is kept; one ASSOCCHANGED still runs once per finished batch and
  from the Refresh button. No settle delay was added: the evidence
  pointed at broken intermediate states, not at notification timing.
- **B4:** every apply now ends with a verification read-back
  (`verify_applied`: desktop.ini parses and points at the new .ico, both
  files Hidden+System, folder Read-only); a failed verification rolls
  the apply back and reports an error instead of pretending success.
  The batch summary gained the honest note "If Explorer still shows the
  old icon, press F5 or use Refresh icons." - justified by the evidence
  that Windows itself does not always repaint immediately in every view.
- **B1:** nothing to remove - the audit found no handles (recorded
  honestly rather than inventing a fix).
- **B5 tests:** `replace_file_keeps_hidden_system_through_replacement`
  (content swapped, attributes intact, no temp leftovers),
  `identical_reapply_skips_the_writes` (modified times unchanged),
  `verification_detects_wrong_content`, `nothing_holds_the_files_after_apply`
  (exclusive open + folder rename probe); rollback byte-exactness, the
  100-folder batch and the non-blocking scheduling tests are unchanged
  and pass. 200 tests total.

### Honest limits

Whether the fix removes the default-icon flash on EVERY view on the
owner's machine must come from the 4.2 manual table. If some row still
fails, the next candidates (in order) are: a longer settle delay before
the immediate notification, sending the notification for the PARENT
before the folder, or per-folder ASSOCCHANGED (the Refresh button
already covers it manually). The Restart Manager probe is available in
debug builds if a third-party process (e.g. a sync client) turns out to
hold the files.

### Notification experiment: minimal reference pattern (Prompt 4.2 follow-up)

Based on the read-only comparison of C:\dev\FolderIcon (FolderIco) and
C:\dev\OurIcon (ours): the disk artifacts are structurally equivalent
(identical desktop.ini shape, relative IconResource, same folder/file
attributes), so the visible-update difference can only come from the
app-behavior layer. The working open-source reference
(IconSwapperGui's ShellIconRefreshService) sends exactly two
notifications: one SHCNE_UPDATEITEM (SHCNF_PATHW | SHCNF_FLUSHNOWAIT) for
the item and one SHCNE_ASSOCCHANGED (SHCNF_IDLIST | SHCNF_FLUSHNOWAIT).

**This is a focused EXPERIMENT, not a proven root cause.** Changed:
`send_folder_events` reduced to ONE SHCNE_UPDATEITEM (full Unicode path,
SHCNF_PATHW | SHCNF_FLUSHNOWAIT) per folder; ASSOCCHANGED switched from
blocking SHCNF_FLUSH to SHCNF_FLUSHNOWAIT; removed the duplicate
SHCNE_ATTRIBUTES / SHCNE_UPDATEDIR / PIDL-form notifications, the
blocking SHCNF_FLUSH on every call, and the 300 ms deferred retry (the
retry was a 4.1 mitigation tied to no documented Shell behavior; the
reference apps have none). The disk path (ReplaceFileW, attributes on
the temp before the swap, skip-identical, verification read-back) is
UNTOUCHED, as agreed from the comparison. Per the SHChangeNotify docs,
plain SHCNF_FLUSH modifies the thread used to deliver notifications and
can deadlock; the reference implementations use only the NOWAIT form.
The previous helper text (navigate away and back) and the removed
Refresh button are unchanged. Explorer behavior remains UNPROVEN until
the owner's manual test: two fresh folders, app stays open, icons
immediate or after F5.

### Bisect result: the heavy notification layer broke F5-refresh (4.2 follow-up)

**The owner ran a five-build git bisect in isolated worktrees** (L0 =
Prompt 4 final `c4f545b`, L1 = 4.1-A `c1e391d`, L2 = 4.1-B `bf0b199`,
L3 = 4.2 `8b9b336`, WIP = the minimal-notification experiment). Two fresh
folders per build:

| Build | Notification layer | Not instant | F5 fixes |
|---|---|---|---|
| L0 | 2 calls: UPDATEITEM(PATHW) + UPDATEDIR(parent, PATHW), no flush | yes | **yes** |
| L1 (4.1-A) | 7+ blocking calls: UPDATEITEM+ATTRIBUTES+UPDATEDIR x2 in path AND PIDL form, all SHCNF_FLUSH, per-batch ASSOCCHANGED(FLUSH), 300 ms deferred second wave, Refresh button | yes | **no** |
| L2 (4.1-B) | same as L1 | yes | no |
| L3 (4.2) | same as L1 + ReplaceFileW/verify | yes | inconsistent |
| WIP | minimal: UPDATEITEM(PATHW\|FLUSHNOWAIT) + batch ASSOCCHANGED(IDLIST\|FLUSHNOWAIT) | yes | **yes** (isolated worktree; a main-folder retest showed "never updated" - shell state from earlier heavy builds may contaminate later sessions, unproven) |

**Conclusion: the heavy notification layer introduced in 4.1-A is the
regression that made F5 useless.** The earlier statement that the
notification layer was "exonerated" was wrong: "not instant" was the
wrong discriminator - the F5-reliability difference was the real signal,
and the bisect caught it. The notification layer is NOT exonerated; the
MINIMAL layer restores the L0 behavior and is now the adopted baseline.

**Unproven hypothesis (why the heavy layer breaks F5):** the blocking
SHCNF_FLUSH storm (7+ synchronous calls per folder, repeated by the
deferred worker 300 ms later - a second wave that can land after the
user's F5) and the ATTRIBUTES/UPDATEDIR-on-folder events make Explorer
re-evaluate and cache an intermediate/negative icon state; F5 then trusts
the poisoned cache. With the minimal NOWAIT set, the Shell's own lazy
re-evaluation still works and F5 picks it up. Which element (FLUSH,
ATTRIBUTES, UPDATEDIR, PIDL duplication, deferred wave) does the damage
was not isolated - not worth more investigation while the minimal layer
works.

**Adopted baseline (one commit):** the minimal notification layer + the
dev-only trace (off by default) + the handle-free real-flow regression
test, keeping every other 4.1/4.2 improvement (icon geometry/size,
ReplaceFileW with attributes on the temp, skip-identical rewrites,
verification read-back, multi-folder batch). UI hint after Apply/Restore:
"If an icon does not update right away, press F5 in the Explorer window
(or on the Desktop)."

### Future improvements (not implemented)

- **Instant refresh like FolderIco:** FolderIco updates immediately where
  our app needs F5. Its binary imports a repaint-forcing arsenal we do
  not use: `EnumWindows` + `RegisterWindowMessageW` +
  `SendMessageW`/`PostMessageW` (direct desktop list-view messaging),
  `InvalidateRect` (forced repaint), `CoInitializeEx` (COM-initialized
  threads), `MoveFileW` (rename events). Any of these - or the rename
  nudge - is a candidate for a future instant-refresh experiment, with
  the rename nudge as the least invasive candidate. Community threads
  (SO 16347805, AutoHotkey 134992) document rename events as the known
  trigger for desktop.ini icon re-reads on Windows 11.
- **Diagnostic instrument warning:** `SHGetFileInfo(SHGFI_ICONLOCATION)`
  is BLIND for desktop.ini folder icons (it returns the default
  imageres.dll entry even for visibly customized folders) - never use it
  again to judge folder-icon state.
- The deferred-worker / blocking-FLUSH / PIDL-duplication code was removed
  with the bisect fix; do not reintroduce it.

### The rename nudge experiment (later REMOVED - did not hold up)

**[CORRECTED 2026-11-05: the A/B test below showed one instant result
for the rename-and-KEEP variant, but the owner's later tests showed the
same delayed behavior with the shipped away-and-back implementation, and
a file-system-watcher comparison showed FolderIco never renames folders
at all. The rename theory is unproven and the nudge was removed in
Prompt 4.3 - see "Icon refresh investigation (final)".]**

The original experiment record: **Decisive A/B experiment (2026-11-05,
owner verified with one look):**
two fresh folders, identical apply code and notifications; folder A got
the current minimal notifications only - stayed on the default icon;
folder B additionally got a REAL rename (`MoveFileW` to its own name with
an invisible zero-width space appended) plus `SHCNE_RENAMEFOLDER` for
both names - **turned red instantly**. A rename event is therefore the
one mechanism that makes Windows 11 Explorer re-read desktop.ini and
repaint immediately; UPDATEITEM/ASSOCCHANGED in any flag combination and
F5 do not. This also explains FolderIco's instant updates: its binary
imports `MoveFileW`/`MoveFileExW`.

**Implemented fix:** `notification.rs::nudge_folder_by_rename` - after
every Apply/Restore (right after the per-folder notification), the folder
is renamed to its own name with an invisible zero-width space appended
and immediately back, sending `SHCNE_RENAMEFOLDER` for each hop. The
visible name and the final path are unchanged; if the folder cannot be
renamed (locked), the nudge is skipped silently and the UI's F5 hint
remains the fallback. Toggle helper `nudge_names` is unit-tested; a
cfg(windows) test verifies the folder ends back under its original name
with no leftover sibling. The A/B experiment file was removed after the
verdict; the handle-free real-flow regression test stays.

**Status:** icons should now update immediately after Apply/Restore. The
F5 hint remains as the documented fallback. Future instant-refresh
alternatives (FolderIco's window-message/InvalidateRect machinery) stay
in Future improvements.

## Icon refresh investigation (final - Prompt 4.3)

The honest summary after four rounds of experiments (write-order changes,
the full notification set, the minimal notification set, the rename
nudge, handle probes, lock probes, a five-build bisect, and a
file-system-watcher comparison against FolderIco):

**What the owner's tests established:**
- The files we write are always correct on disk (desktop.ini, .ico,
  attributes verified repeatedly, including by read-back).
- Windows 11 shows the new icon with an inconsistent delay: usually after
  leaving and re-entering the folder, sometimes only after about a
  minute, always after a restart of the app or Explorer.
- A plain Python script that writes the same files with NO notifications
  behaves the same way - this is Windows behavior, not a bug in our write
  logic.
- The five-build bisect: the minimal notification layer restores
  "F5 reliably refreshes" (the Prompt 4 final behavior); the heavy layer
  (blocking SHCNF_FLUSH storm, ATTRIBUTES/UPDATEDIR/PIDL duplicates,
  deferred second wave) actively made it worse and was removed.
- FolderIco (observed live with a file-system watcher): it NEVER renames
  folders; it writes a random-named .ico, sets the folder Read-only
  attribute, then writes/edits desktop.ini in place - the same shape as
  ours. Its FIRST apply on a fresh folder is also not always instant.
- A Refresh message (the F5 command, WM_COMMAND 0x7103) posted to the
  Desktop and Explorer views made all earlier folders show their icons
  at once in one case, but not reliably in the others.
- The rename-nudge experiment (rename to an invisible-suffixed name and
  keep it) appeared instant once, but was not reproducible in the shipped
  flow and was removed. Renaming user folders is forbidden by the owner.

**What remains UNPROVEN:** the actual internal cause of the delay
(Explorer's folder-icon evaluation policy on Windows 11 is not
documented); whether the 0x7103 view-refresh message reliably helps (one
positive observation, several neutral ones); whether anything an
third-party process can do makes the first apply instant.

**Final decision (Prompt 4.3):** stop root-cause hunting. Keep correct
writes (ReplaceFileW with attributes on the temp, skip-identical,
verification read-back), keep the minimal notification layer (one
UPDATEITEM per folder, one ASSOCCHANGED per batch, FLUSHNOWAIT only), add
ONE best-effort view refresh per batch (`refresh_shell_views`: post the
shell view's internal Refresh command 0x7103 to every open Explorer view
and the Desktop hosts via PostMessageW - fails safe if ignored), and
tell the user honestly in the UI what to do when an icon is late.
`SEND_VIEW_REFRESH` is a constant set to true; set it to false if the
message ever causes trouble.

**windows-sys feature added (named per the rules):**
`Win32_UI_WindowsAndMessaging` - needed for `EnumWindows`,
`EnumChildWindows`, `GetClassNameW`, `PostMessageW` and `WM_COMMAND` in
`refresh_shell_views`. ARM64 check stays green.

## Update check (Prompt 9)

- **Manual only, and the first and only network exception.** The check runs
  when the user clicks the circular button inside the version pill on the
  home screen — never at startup, never in the background, no downloads, no
  installs. The webview still makes zero network requests (the CSP and
  `capabilities/` are untouched); the request is made from Rust.
- **Client: WinHTTP via `windows-sys`** (feature `Win32_Networking_WinHttp`,
  the only Cargo change). No new crates; Windows' own TLS and certificate
  store and the system proxy settings are used, nothing extra ships, and it
  is ARM64-safe. One GET to
  `https://api.github.com/repos/EhsanKarimiRX/erx-tools-windows/releases/latest`
  is the whole protocol; the answer is only read, never executed. Certificate
  errors are never ignored, the redirect policy is never changed.
- **The remembered release-page URL lives in memory only** (Tauri managed
  state, cleared whenever the result is not `UpdateAvailable`) — nothing is
  stored on disk, no persistence, state resets to gray at every start.
- **URL safety:** only URLs starting with exactly
  `https://github.com/EhsanKarimiRX/erx-tools-windows/` are openable
  (length- and character-checked); anything else falls back to the plain
  releases page, and `open_update_page` re-checks whatever it is about to
  open and takes no arguments from the frontend.
- **Draft and pre-release releases are ignored by design**, so beta builds
  for friends must be published as normal (non-pre-release) releases with a
  version tag like `v0.2.0`.
- **The release tag must match the app version.** A Rust test asserts
  `tauri.conf.json`, `package.json` and `Cargo.toml` (`CARGO_PKG_VERSION`)
  carry the same version, so bumping only one of them fails loudly.
- **SemVer is hand-written** (`update_check/version.rs`): parsing, ordering
  and pre-release rules for GitHub tags, no SemVer crate. Versions are shown
  normalized (no leading `v`).
- **Every state is honest:** gray (not checked / checking), blue (update
  available), green (up to date), red (check failed) — color is never the
  only signal (tooltip + aria-label + popover text on every state). A
  spinner with `prefers-reduced-motion` fallback replaces the arrow while
  checking.
- **Debug-only fake switch:** `ERX_FAKE_UPDATE` (`available` / `uptodate` /
  `norelease` / `failed`) returns fake results after a 700 ms delay so the
  owner can see every badge state before any release exists. It lives inside
  `#[cfg(debug_assertions)]` and never ships in release builds.

## App rename to "ERX Tools" (Prompt 13, 2026-11-08)

- **The installed app name, the main window title and the home-screen heading
  become exactly "ERX Tools"** (`productName` and window title in
  `src-tauri/tauri.conf.json`, `<title>` in `index.html`, `<h1>` in
  `src/app/HomeScreen.tsx`). The GitHub project name stays
  `erx-tools-windows`; repo URLs and historical docs are unchanged.
- **Option chosen: productName change only.** The NSIS installer derives the
  install folder, shortcut names and uninstall registry key from
  `productName`, so v0.2.2 installs next to an existing "ERX Tools for
  Windows" install instead of replacing it. The owner accepts this and will
  tell users to uninstall the old app by hand.
- **Rejected: NSIS `NSIS_HOOK_PREINSTALL` migration hook** (silently
  uninstalling the old version first) — untestable by the agent without
  running installers, and a broken hook risks breaking every install; too
  few users to justify it.
- **Rejected: custom NSIS template** (decoupling display names from registry
  keys) — a ~970-line template copy must be kept in sync with every CLI
  update; fragile.

## Desktop Icons: Control Panel CLSID fix + Windows settings button (Prompt 13, 2026-11-08)

- **Control Panel CLSID corrected** to `{5399E694-6CE5-4D6C-8FCE-1D8870FDCBA0}`.
  Evidence: on Windows 11 build 26300 (26H2) the owner ticked Control Panel in
  Windows' own Desktop Icon Settings and Windows wrote exactly that value
  (`= 0x0`) into `HKCU\...\HideDesktopIcons\NewStartPanel`; the GUID the app
  used until now (`{5399E694-6CE5-4D6D-8792-F8F34E1E2E6F}`) does not exist
  anywhere in that build's registry (not in `HKCR\CLSID`, not in the Desktop
  namespace). Reading state always uses the new primary CLSID only.
- **Old GUID kept as a best-effort legacy write** (`legacy_clsids`): after the
  primary write+read-back succeeds, the old value name gets the same 0/1 so
  older Windows builds — where the shell may still key the icon under the old
  CLSID — keep working. UNVERIFIED on any other build; legacy write failures
  are silently ignored and never shown to the user.
- **Icons re-laying out when one is hidden is Windows' own behavior** — the
  owner reproduced it with Windows' own settings dialog, and the app never
  touches icon positions (zero IconLayouts/Bags/sort code). The refresh code
  (ASSOCCHANGED + 0x7103) was left unchanged on purpose. Instead, a button
  opens Windows' own dialog via `rundll32.exe shell32.dll,Control_RunDLL
  desk.cpl,,0` (spawned from the SystemRoot path, CREATE_NO_WINDOW, both
  arguments as fixed literals, never via a shell), and the section states
  honestly that ERX Tools never moves or saves icon positions. The app never
  guarantees icon order.

## Command Tips redesign (Prompt 13, 2026-11-08)

- **`winget upgrade --all` removed on purpose**: it can silently update dev
  tools such as Python and break projects that depend on the old version.
  Replaced by "Update one app": run `winget upgrade` to list, then update a
  single app with `winget upgrade --id <AppId> --exact` (the new entry's
  wording is new, but the command family was verified in Prompt 5f; the
  `--id` variant was never executed here).
- **Category headings (Apps/Files/Repair/Network/System info) removed**; the
  main list keeps exactly 6 tips and the other 5 move into a collapsed
  "More commands" drawer (closed by default, same state-toggle pattern as
  the Awake options drawer).
- **`<placeholders>` replaced by realistic sample text shown in green**
  inside the code box (no angle brackets anywhere — `<…>` text breaks
  PowerShell commands), each with a "Replace the green text with …" note
  under its own box. Sample text is copied as-is, which is safe: every
  default simply fails to resolve (nonexistent path / no matching package).
- **One box per step**: multi-step commands (Wi-Fi password, Repair system
  files) show each step as its own code box with its own Copy button and a
  step label, so Copy always copies exactly the one line shown.
- **Card layout**: each command is its own bordered card, so a note can
  never look like it belongs to the next command.
- Still frontend-only and static: no command is ever run by the app; the
  copy fallback chain and the closing honesty note are unchanged. The green
  colors are hard-coded (#15803d light / #4ade80 dark) because theme.css
  has no green variable; the dark override uses the same
  `@media (prefers-color-scheme: dark)` mechanism as theme.css.

## Hardware-check tips added to "More commands" (Prompt 13, 2026-11-09)

- **Four hardware-check tips added at the top of the "More commands"
  drawer** (for checking a second-hand or suspicious laptop/PC):
  graphics card hardware IDs, BIOS model/serial, RAM modules and total,
  drive size/model.
- **All are read-only PowerShell queries** (Get-CimInstance, Get-PhysicalDisk,
  Get-Disk), still static copy-only text.
- **They were NOT executed by the agent** (the output contains serial numbers
  and hardware IDs) and are verified by the owner manually.
- **A BIOS serial step was added** because the baseboard serial can differ
  from the product serial.
- The drawer now contains 9 tips total (4 new hardware + 5 existing);
  `COMMAND_TIPS_MORE.length` drives the drawer label "More commands (9)"
  automatically.

## Favicons tool (Prompt 11, 2026-11-12)

- **Name:** "Favicons" (tool id favicons, Rust module tools/favicons). It
  replaces the owner's old Python program RXfavicongenerator.py.
- **Output is a folder** `<site name>_favicon_package` (unique suffix _1,
  _2, ...), not a ZIP. No zip dependency.
- **Files:** favicon.ico (16, 32, 48; PNG-compressed frames),
  favicon-16x16.png, favicon-32x32.png, apple-touch-icon.png (180, opaque
  on the background color), android-chrome-192x192.png,
  android-chrome-512x512.png, optional
  android-chrome-maskable-512x512.png (logo at 60% on a solid background),
  site.webmanifest (built with serde_json), favicon-snippet.html, and
  favicon.svg when the source is an SVG.
- **ICO sizes:** the old program's ICO sizes (up to 256) were reduced to
  16/32/48 to keep favicon.ico small.
- **Input detection:** the input type is detected by file CONTENT, never
  by extension. Supported: PNG, JPEG, WebP, BMP, GIF, TIFF, ICO, SVG.
  HEIC, AVIF, PDF, PSD and gzip files are rejected with a friendly
  message.
- **SVG support:** resvg 0.49 with default features off (no text, no
  fonts) and raster-images on. External image hrefs are disabled; data
  URIs work. SVG text is NOT rendered (the UI warns). The SVG is rendered
  once into a 1024 px master and then follows the same pipeline as raster
  images.
- **Alpha-correct resizing:** resizing is done in premultiplied alpha
  (Lanczos3) to avoid dark fringes at transparent edges.
- **Two padding options:** "Favicon padding" (favicon.ico, 16, 32;
  default 0) and "Home screen icon padding" (Apple touch icon 180, Android
  192/512; default 10). The old Python program padded only favicon files;
  Apple and Android icons are used for Safari and Chrome home screen
  shortcuts, so they get padding too. The maskable icon ignores both
  options (fixed 60% logo size) because Android crops it.
- **Preview enlargement:** the preview enlarges the 16 and 32 px icons to
  96 px (pixelated) so padding is visible.
- **Commands:** `#[tauri::command(async)]` with the prefix favicons_. File
  and folder dialogs are opened from Rust; no capability or plugin
  permission changes were needed.
- **Known harmless detail:** `cargo tree --duplicates` lists tiny-skia
  0.12.0 twice (same version, different feature sets: one via image/png,
  one via resvg).
- **No cross-tool imports:** the UI imports nothing from other tools; the
  color field is local (ColorField.tsx) instead of reusing the Folder Icon
  one.

## Quantum Resistance Vault (v0.3.0, 2026-11)

The technical details of the file format are in docs/VAULT_FORMAT.md. This section records WHY things were decided.

- **Symmetric cryptography only.** No RSA and no elliptic curves; the data is protected by a key made from a long random passphrase. "Quantum resistance" is a design goal here, never a promise.
- **Random words, not passwords chosen by the user.** The EFF Large Wordlist (7776 words, CC BY 3.0 US, dice numbers removed). Default 10 words (about 129 bits), range 6 to 12, a warning below 8. The words come from Windows randomness with rejection sampling, are all different, and a word can be replaced at most 3 times. They live in Rust only; the web page gets them for display and never sends them back.
- **Argon2id with 256 MiB, passes tuned to about 0.7 seconds on the user's PC (at least 2).** The parameters are stored in the header so any PC can decrypt. Reading accepts only 8 MiB to 512 MiB, 1 to 10 passes and 1 to 8 lanes, so a damaged or hostile header cannot make the app allocate gigabytes.
- **XChaCha20-Poly1305 in the STREAM construction with 1 MiB chunks.** Chosen for big files (constant memory, truncation detected through the last-block flag) and for the 24-byte nonce.
- **The header is the associated data of every chunk, plus an HMAC-SHA256 commitment tag.** A wrong passphrase is detected before any data is decrypted, and any change to the header breaks every chunk.
- **Zstandard level 3, skipped for types that are already compressed.** A speed decision only. Known side effect: the size of the output shows how well the data compresses.
- **The file name is stored inside the encryption in a fixed 1024-byte block.** The output is named without the original file type; the real name returns when decrypting and is treated as untrusted (cleaned into a safe name).
- **Folders become one archive stream** with sorted names. File dates, attributes and permissions are NOT stored. Links and devices are refused. Limits: 500,000 items, 64 levels, 2048 bytes per path.
- **Split output in parts of 500 MB, 1 GB or 2 GB** (below the FAT32 limit), at most 999 parts. The part header only gives friendly error messages; the real protection is the authentication of the stream.
  Update (v0.4.2): parts are named name.001.erx, name.002.erx, ... since v0.4.2; see the v0.4.2 entries at the end of this file.
- **The original is never changed and nothing is overwritten.** The output is written to a temporary .erxtmp file, checked by decrypting it into nothing (verify-after-writing), and then renamed. Cancel removes the temporary files (tested by hand by the owner). Leftovers of a crash or End task that are at least one hour old are removed when the next operation starts in the same output folder (covered by an automated kill test).
- **No panics in the Vault code.** The release profile uses panic = "abort", so non-test code has no unwrap, expect or panicking indexing. Keys and passphrases are kept in zeroizing buffers.
- **Test-only code.** encrypt_stream, decrypt_file, KdfParams::DEFAULT and a few passphrase helpers exist only for tests (cfg(test)); the temporary dead_code allowance was removed.
- **Size claims.** The UI and the docs say "tested up to 8 GB". The manual test was an 8.4 GB folder (about 65 seconds, 12 to 18 MB of memory, with and without split output, Microsoft Defender on). The format itself has no practical limit. An earlier text promised 20 GB; it was removed because it was never tested.
- **Honest limits** are shown in the README and the release notes: no recovery, no professional audit, the original stays on disk, the header is visible, no protection against malware, tested on Windows 11 x64 only.

## System information card (v0.4.0, 2026-11)

- **What it is:** a read-only device card at the very top of System Manager: processor, graphics, RAM, drives, Windows version, and battery health (or uptime on a PC without a battery). The design is the owner's own HTML mockup. The card is always dark and sits directly on the app background (a first version with a black stage behind it looked bad and was removed). In the light theme the card is a little more opaque so it does not look washed out. The 5:3 shape and the six cells were kept; the card grows taller when text wraps, and names are never cut.
- **Static, not live.** Everything is read again every time System Manager opens and when the small refresh button is pressed. No polling, no timers. This is how a RAM upgrade or a new drive shows up the next time the page opens.
- **No new crate.** Only features were added to existing dependencies: windows-sys (Win32_System_IO, Win32_Devices_DeviceAndDriverInstallation) and windows (Win32_Graphics_Dxgi). It compiles for x64 and ARM64; no license change.
- **No administrator rights and no WMI.** Windows version and processor name: registry. Core count: GetLogicalProcessorInformationEx. RAM total: GetPhysicallyInstalledSystemMemory. RAM modules, type and speed: the raw SMBIOS table (GetSystemFirmwareTable), parsed by pure, tested code that never panics. Graphics: DXGI (WMI AdapterRAM stops at 4 GB). Drives: every physical drive is opened with zero access rights and asked with DeviceIoControl. Battery: the battery device interface (full-charge capacity divided by design capacity).
- **Each field is read on its own.** A reader that fails shows "Not reported" in its cell and never breaks the card.
- **Empty slots are NOT shown (owner decision).** Windows has no reliable way to know about free RAM or M.2/SATA slots (soldered RAM, wrong BIOS tables). The app shows only what is installed.
- **Several items:** the cell shows the first one plus "+N more". A More button in the card footer opens a list of everything (all graphics cards, all RAM modules, all drives). The button exists only when there is something extra: more than one graphics card, more than one drive, or more than two RAM modules.
- **Graphics order:** a discrete card first, the processor's graphics after it; a PC with only processor graphics shows that one. Processor graphics are recognised by name (Intel without Arc, AMD "Radeon ... Graphics") or by having almost no own memory. This is a heuristic and can be wrong for unusual cards.
- **RAM text:** "2 x 16 GB" (or "16 GB + 8 GB") instead of "Slot 1 / Slot 2", because Windows does not reliably say which physical slot a module sits in. Memory type (DDR4, DDR5, ...) and speed come from the BIOS and are shown only when reported.
- **Internal drives only.** USB sticks, memory cards, virtual and network disks are skipped. Drive sizes use maker units (1 TB = 10^12 bytes); RAM uses binary units. Drives are listed in Windows drive-number order.
- **Sixth cell:** battery health with a small bar on a PC with a battery; uptime on a PC without one, labelled "since last full restart" because Fast Startup keeps Windows running across Shut down. Some batteries report only percentages or no cycle count; the card then says "Health not reported".
- **Privacy:** no computer name, serial number, MAC or IP address is read or shown. Nothing is stored or sent anywhere.
- **Known limits:** a USB UPS on a desktop PC may be seen as a battery; the values were checked by hand on one PC only (Windows 11 x64); Windows 10 and ARM64 are untested.

## Metadata Remover (v0.4.0, 2026-11)

- **What it is:** a new tool (id metadata-remover, tile "Metadata Remover", tile description "Remove Metadata from your files", icon Eraser) that removes hidden data from PHOTOS and VIDEOS. It never re-encodes pixels or video: bytes are copied or replaced in place, so quality does not change.
- **Scope (owner decision, 2026-11-15):** photos and videos only. Audio, Word and PDF files are NOT supported (not useful enough for the effort). Everything ships as ONE release, v0.4.0, together with the system information card.
- **Formats in v0.4.0:** JPEG, PNG, WebP, GIF, BMP (report only: there is nothing to remove), single-page TIFF, HEIC, and the videos MP4 and MOV (the ISO base media family), MKV (Matroska) and WebM (the same Matroska handler). M4V (refused by content since 2026-11-18), AVI and WMV are not supported. HEIC and TIFF are included on the consultant's recommendation (the smaller scope leaves room); if a handler cannot be made safe, it is removed from the supported list instead of shipping a doubtful one.
- **Detection by content, never by extension** (the same rule as the Image Converter).
- **Architecture:** one handler per format reads the file with Read+Seek (headers only, never the whole file in memory) and returns (a) findings: what hidden data exists, for the "found" list before cleaning, (b) a list of things that are kept, and (c) a PLAN: an ordered list of operations Copy(range), Insert(bytes) and Zeros(count). One shared executor writes the plan to a temporary file as a stream. Scanning and cleaning therefore use the same code: what the user is shown is what is removed.
- **Lossless by construction.** JPEG, PNG, WebP and GIF: metadata segments and chunks are cut out. MP4, MOV and HEIC: metadata boxes are overwritten in place with free boxes of the same size (offsets stay valid, the file does not shrink); creation and modification times in the movie headers are set to zero; timed-metadata tracks (GPS, telemetry) are turned into free boxes. MKV: the Tags and Attachments elements are overwritten in place with Void elements of the same size, and the title, date and writing-program fields of the segment info are blanked in place; nothing is moved. TIFF: metadata entries are removed from the directory and the data they pointed to is overwritten with zeros (nothing is moved). The exact details are written down in docs/METADATA_REMOVER.md when the tool is finished.
- **Orientation is kept by default** (checkbox): a fresh minimal EXIF block that holds only the Orientation tag is written (JPEG, WebP; an eXIf chunk for PNG), so phone photos stay upright. The color profile (ICC) is kept by default (checkbox to remove it; colors may shift). Data after the end of the image (the video of a motion photo, extra pictures, gain maps) is always removed and reported.
- **Output naming:** nameERX.ext (the same extension as the original), in the folder of the original or in one chosen folder; a taken name counts up (nameERX (1).ext). A file without metadata is skipped: no new file is made and the UI says "This file has no metadata."
- **The original file is never modified or deleted by the tool** (owner requirement). The new file gets the current file-system dates.
- **No overwrite, safe writing.** The output is written to <name>.<8 hex>.erxtmp in the same folder and then moved with MoveFileExW WITHOUT MOVEFILE_REPLACE_EXISTING, so Windows itself refuses an existing target (atomically, on every file system). std::fs::rename is not used because it replaces existing files. A taken name is retried with the next number. Temporary files older than one hour are removed at the start of the next batch.
- **Verification before the final name:** the finished temporary file is analysed again with the same handler (nothing removable may be left) and, for images, decoded and compared with the original (same size and same pixels); videos are re-parsed and checked structurally. A file that fails verification is reported as failed and its temporary file is removed.
- **No new crate.** Pure Rust parsers. kamadak-exif (already present) only READS EXIF for the found list; the image crate only checks results. Only existing windows-sys features are used (MoveFileExW is in Win32_Storage_FileSystem, already enabled). A tiny CRC-32 is hand-written for new PNG chunks. Facts checked in the dependency sources on 2026-11-15: kamadak-exif 0.6.2 reads JPEG, PNG, WebP, HEIF/AVIF and TIFF through read_from_container; fields and get_field live on the Exif value; there is no HostComputer tag constant.
- **Limits:** 200 files per batch, files only (no folders), 256 MB per image, 16 GiB per video (a limit in code; the README will only state what was tested). Streaming copy keeps memory small. Batch with live progress and cancel (cancel also stops a running file and removes its temporary file).
- **Hostile input:** every parser is bounds-checked, returns a Result, never panics, and limits the number of segments, chunks and boxes. Tests cut every sample at every length and flip random bytes with a fixed pseudo-random sequence.
- **Honest limits (UI and README):** only metadata fields are removed. It cannot remove what is visible in the picture or video, watermarks, the file name, the dates of the new file, traces inside the video stream itself (for example encoder settings text) or other copies of the file. It is not a guarantee of anonymity.

- **Timed-metadata tracks and their samples (found with the real iPhone sample, 2026-11-16):** turning a track into a free box is not enough, because its samples (location, motion data) stay inside mdat. The samples are located through the sample tables of the track (stsz, stsc, stco or co64) and overwritten with zeros as well, and only when they lie inside an mdat box; otherwise the file is refused as unusual. In fragmented files (moof or mvex) tracks are left in place and the UI says so. Removed boxes are overwritten with free boxes of the same size, so every offset stays valid and the file does not shrink. The in-place replacement logic is in patch.rs and is shared by the other container handlers.
- **MKV attachments (decision for the MKV handler):** only attached pictures (cover art) are removed. Attached fonts are kept, because styled subtitles need them. Chapters are content and are kept.

- **MKV and WebM handler details (2026-11-16):** both containers use the same code and are shown as MKV. Tags, attached pictures and the file-name fields of the segment info are replaced in place by Void elements of the same total size; the title and the date are removed the same way; the muxing and writing program names are required elements, so their text is overwritten with zeros instead. A CRC-32 element inside a changed element is also replaced by a Void element, otherwise its checksum would no longer match. Only element headers are read, so even a very large file needs little memory. A Segment of unknown size is accepted; an unfinished recording with an element of unknown size inside the Segment is refused as an unusual structure.

- **File pipeline (2026-11-16):** one file is cleaned like this: analyze, write the plan into a temporary file in the output folder, check it, then move it to its final name with MoveFileExW without MOVEFILE_REPLACE_EXISTING (a taken name counts up; a short lock by antivirus is retried up to 5 times, 150 ms apart). The check before the final name has three parts: the written size equals the plan, the new file is analyzed again by the same handler and must have nothing left to remove, and for photos the RGBA pixels of the original and the copy are compared through a SHA-256 digest (one picture in memory at a time). The pixel comparison is skipped, and the result says so, for videos, HEIC, pictures the image decoder cannot read and pictures over the 80 MP limit. A failed check removes the temporary file and reports the file as failed. Cancel removes the temporary file. Temporary files older than one hour are removed when the next file is cleaned in the same output folder.

- **HEIC handler (2026-11-17, checked with five real samples: three iPhone-style grid photos, one Samsung-style two-item file, one single-item file):** the Exif item and the XMP item (a "mime" item of type application/rdf+xml) are removed in place. Their data is overwritten with zeros (it must lie inside mdat, or inside idat for construction method 1; any other place, or a place that overlaps a picture item, refuses the file as unusual), and the item type in the infe entry is changed to "free", so no reader takes the zeros for metadata. The file keeps its size and every offset stays valid; tiles, thumbnails and the HDR gain map are never touched. The rotation of a HEIC photo is stored with the picture (irot, imir), not in Exif, so removing Exif does not turn the photo and the "keep rotation" option has no effect on HEIC. The color profile is a property of the picture and stays; the UI says it cannot be removed from HEIC files. infe entries older than version 2, iloc versions 0, 1 and 2, and offset, length and base sizes of 0, 4 or 8 bytes are supported.
- **Pixel check for HEIC (2026-11-17):** the original and the cleaned copy are both decoded by Windows (through the Image Converter's HEIC decoder, converted to PNG in memory) and the SHA-256 digests of the PNG bytes are compared. If Windows cannot decode the original (for example the HEIF codecs are missing), the check is skipped and the result says the pixels were not compared; if only the cleaned copy cannot be read, the file is reported as failed. Other readers (for example Apple software) were not tested with the cleaned files.

- **Metadata Remover commands (2026-11-17):** mr_pick_files, mr_pick_output_folder, mr_scan_files, mr_clean_files, mr_cancel and mr_reveal_files, all registered once in lib.rs; dialogs and "show in Explorer" run in Rust, so the capabilities stay core:default. Scanning reads only headers and returns, for each file, one of three kinds: found (hidden data exists, with the findings and the kept notes), clean (it says "This file has no metadata.") or unsupported (with a reason); a bad file never fails the whole scan. Cleaning runs one batch at a time (a static busy flag; a second call is refused) with at most two files at the same time, because the work is limited by the disk and the pixel check of a big photo needs a lot of memory; the cancel flag is a static too, so no managed state was added. Cancelling stops the files that are being cleaned (their temporary files are removed) and marks the rest as skipped. Progress events carry the index, the status (working, done, nothing, failed, skipped), the bytes done and total of the running file (at most one event per file every 100 ms), the output path and sizes, what was removed and kept, and whether the pixels were compared. The list is limited to 200 files in Rust as well as in the UI. The summary has four numbers: cleaned, already clean, failed, cancelled.

- **TIFF handler (2026-11-17, checked with one real sample: one page, 15 uncompressed strips, the directory at the end of the file, a document name and a color profile):** classic TIFF with one picture, either byte order. The metadata entries are taken out of the directory (IFD), which is rewritten with the entries that stay, and the freed space at its end is overwritten with zeros; the data the removed entries point to, and the whole Exif and GPS directories with everything inside them (also the Interop directory), are overwritten with zeros. The file keeps its size and every offset stays valid. Removed: document name, page name, image description, make and model, software, date, artist, copyright, host computer, XMP, IPTC, Photoshop data, Exif, GPS and, by option, the color profile. Kept: every tag that describes the picture, the rotation (the orientation tag always stays; the "keep rotation" option has no effect on TIFF), and every unknown tag, so GeoTIFF georeferencing stays because it is part of the content. The removed data must not overlap the picture data or the data of a kept entry; otherwise the file is refused as unusual. Refused with a clear message: files with more than one page, RAW files (a DNG version tag), files with sub-pictures, and files without strips or tiles. Data appended after the last structure of the file is not detected. BigTIFF is not supported.

- **WebM and M4V (owner decision, 2026-11-18):** WebM is supported. It uses the existing Matroska (MKV) handler; its EBML DocType is not used to refuse a file, and the result is shown as MKV because the tool names the handler, not the extension. The input-format hint of the tool names WebM. M4V is not supported and is refused by content, never by the file name: an M4V brand in the ftyp box (the major brand or one of the compatible brands) refuses the file with "M4V files are not supported", while ordinary MP4 brands keep working. The check is complete and bounded: the whole ftyp box is read (at most 64 KiB, about 16,000 brands) and every brand in it is inspected, so an M4V brand far down the compatible-brand list is refused too, and the identifiers M4V , M4VH and M4VP all count. An ftyp box that is invalid, cut short, or larger than the bound is refused as damaged or unusual and is never handed to the MP4 handler. Neither format was tested with a real sample; the M4V refusal and the WebM routing are covered by unit tests only.

- **Split parts are named name.001.erx (v0.4.2):** The owner wanted every part to end in `.erx` instead of a number after the type. The old style `name.erx.001` is not written or read any more. Old sets can be renamed by hand because the part headers did not change; the release notes say so. The part header (same UUID, expected number), not the digits in the name, decides what belongs to a set, because an unsplit file can legitimately be called `scan.001.erx`; a neighbouring vault file with another UUID is ignored. The conflict check depends on the output mode: unsplit output checks only `name.erx`; split output checks only `name.001.erx` to `name.999.erx`; so unrelated files such as `scan.003.erx` do not block an unsplit encryption. Known limit: a missing LAST part is reported as a damaged file, as before.
- **Only two installers (v0.4.2):** Releases have only the x64 and the ARM64 installer. The base config already used `downloadBootstrapper`, so the "with-webview2" files and `src-tauri/release-configs/` were removed. `scripts/build-release.mjs` refuses to build when `webviewInstallMode.type` is not `downloadBootstrapper` and refuses an installer bigger than 50 MB. Consequence: a PC with no WebView2 and no internet cannot install until Microsoft's WebView2 Runtime is installed first; the release notes and the README say so.

## Archived decision logs (Prompts 5 and 6)

These two logs were kept in `docs/` until v0.4.2 and were moved here unchanged (only the heading levels were lowered). They are history, and some of what they describe was changed later: the Organize feature and the built-in desktop icon controls of System Manager were removed in v0.4.1, and `docs/SYSTEM_MANAGER.md` describes the current behaviour.

### Prompt 5 — System Manager: decisions log

Owner decisions, with reasons. Do not reverse any of these without asking the owner.

#### Structure
- One tool tile "System Manager" with five sections in this UI order: Awake, Desktop Icons, Organize, Quick Launch, Command Tips.
- Awake is first because the owner expects it to be the most used section.
- Build order = UI order (5b Awake, 5c Desktop Icons, 5d Organize, 5e Quick Launch, 5f Command Tips). Each section is usable on its own.

#### Awake — power-plan timeouts, NOT SetThreadExecutionState
- Decision: while Awake is ON, the active power plan's Sleep, Hibernate and Display-off timeouts are set to Never (AC and battery). Turning Awake off restores the original values.
- The earlier draft used SetThreadExecutionState (PowerToys Awake style). REJECTED by the owner.
- Reason (owner): the owner uses Awake while a long, expensive computer run is in progress. Compare the worst cases:
  - Execution-state approach: if ERX Tools crashes (for example under heavy CPU load), Windows immediately returns to normal rules, the PC may go to sleep and the run is lost. Expensive and unrecoverable.
  - Power-plan approach: if ERX Tools crashes, the PC simply stays awake; at worst the screen stays on until one setting is changed back. Cheap and recoverable.
  - Therefore the power-plan approach is the safer failure mode for the owner's real use.
- Consequences and mitigations: original values are saved to a state file on disk BEFORE any change; the next launch detects an unfinished Awake and handles it; restore is per setting and never overwrites a manual change; a manual change in Windows Settings switches Awake off and notifies the user.
- Default: the display is also set to Never (a run may be image-related and need the screen on). Option "Let the screen turn off normally" lets the display follow the normal timeout.
- The simple toggle is all the user sees; Options live in a collapsible drawer. Default timer = none (stays on until turned off). Optional timer 1/2/4 hours, which only runs while the app is open.
- Closing the app while Awake is on shows 3 choices: restore and close / keep Awake on and close / cancel. A yellow note under the toggle tells the user they may close the app and Awake stays on.
- Honest limits shown in the UI: Awake blocks only automatic sleep/screen-off; manual Sleep still sleeps; the laptop lid follows the Windows lid setting.
- No helper processes.

#### Desktop Icons
- Five icons: This PC, Recycle Bin, Control Panel, Network, User's Files.
- The owner's need: Windows buries this setting; he wants easy access. Technical detail (absent value = Windows default per icon) is handled by the agent.

#### Updates / winget
- NO winget update buttons in the app. The owner prefers PowerShell for this.
- Instead, the "Command Tips" section shows copyable commands (including `winget upgrade`).
- This also removes winget table parsing and keeps the app fully offline.

#### Organize
- One engine, three targets: Desktop, Downloads, Custom folder.
- Owner priorities: nothing is ever deleted; a very simple preview explains what will happen BEFORE applying; honesty about OneDrive.
- Preview before applying: accepted. Undo for the last run per target: accepted.
- Desktop uses 3 categories (Apps / Documents / More); Downloads uses 7; Custom folder uses content types only and leaves executables, runtime files and unknown types in place.
- Real folders are never touched. Cloud-only OneDrive files are skipped. ERX Tools never changes OneDrive settings; if the Desktop is in OneDrive, the panel says so.
- Undo may remove only EMPTY category folders created by the tool itself.

#### Quick Launch
- Buttons inside the panel (no desktop shortcuts): Control Panel, Defragment and Optimize Drives, Command Prompt, PowerShell, Device Manager, Services, Microsoft PC Manager.
- Disk Cleanup NOT included (PC Manager's cleanup is better). Task Manager NOT included (already easy to reach).
- Admin variants only for Command Prompt and PowerShell.
- PowerShell: prefer PowerShell 7 if installed, else Windows PowerShell.
- PC Manager is not preinstalled: if installed, open it; if not, explain honestly and offer the Microsoft Store page. No winget install.

#### Command Tips
- Static, copy-only list at the very bottom. ERX Tools never runs these commands.

#### Global
- Windows 10 and 11. No permanent admin. No silent failures. Honest reports. English UI. Final wording reviewed by the owner at 5g. The owner pushes to git; the agent never does.

#### Organize restructure (Prompt 5h, owner decision 2026-11-07)
- Organize now has two tabs: Desktop and Folder.
- Desktop tab: unchanged behavior — loose files only, three folders: Apps (programs and shortcuts), Documents (Word, PDF, Excel and similar), More (the rest). Windows virtual icons are ignored.
- Folder tab: the user picks any folder (or the Downloads quick button) and chooses "Sort by": Format, Date or Size (the owner preferred one selector over separate sub-groups).
- Date mode exists mainly for sorting family photo folders by the year they were taken. Date sources: photo date taken (EXIF), date created, date modified. Folders by year (default) or year and month. Files with no usable date go into a folder named "Date not found".
- Size mode uses fixed buckets: Under 1 MB, 1-10 MB, 10-100 MB, 100 MB-1 GB, Over 1 GB (binary units).
- Only the top level of the chosen folder is organized; sub-folders are never entered or changed (unchanged safety rule).
- In folders other than Downloads, program/runtime files and shortcuts stay in place in Date and Size modes.
- Photo date taken uses the pure-Rust crate kamadak-exif (offline). Cloud-only OneDrive files are never opened for reading.
- The Desktop folder cannot be chosen in the Folder tab (use the Desktop tab).
- Nothing else about safety changed: no deletes, no overwrites, preview first, undo for the last run per target.

### Prompt 6 — HEIC input: decisions

1. **Approach: decode HEIC/HEIF through Windows' own WIC codec** (the user's installed Microsoft HEIF + HEVC extensions). We ship NO decoder. Reason: no LGPL/AGPL obligations, no HEVC patent exposure for us, zero size impact, fully offline.
2. **Rejected:** bundling libheif/libde265; the pure-Rust `heic` crate (AGPL); Media Foundation. Do not use them.
3. **Scope:** HEIC/HEIF **input only**. Outputs stay JPEG, PNG, WebP, BMP, TIFF. Only the **first (primary) image** of a file is converted (same convention as animated GIF/WebP today). Depth maps, gain maps, Live Photo video: ignored.
4. **No color management in v1.** Output pixels are treated as sRGB; ICC is dropped as for all other formats. iPhone photos are usually Display P3, so colors may look slightly less vivid. This is stated honestly in the UI (6d). Do NOT implement ICC/color transforms in this prompt.
5. **10-bit HEIC is reduced to 8-bit** (the pipeline is RGB8/RGBA8). Accepted for v1.
6. **COM binding crate:** `windows-sys` normally provides only raw function declarations and opaque COM pointers, with NO callable interface methods. The investigation assumed only a feature flag was needed — that is probably wrong. Pre-approved by the owner: add the official **`windows`** crate with `default-features = false` and ONLY the features required for WIC/COM (expected: `Win32_Graphics_Imaging`, `Win32_System_Com`, `Win32_Foundation`; add others only if the compiler demands them). **Hand-writing COM vtables is forbidden** (too error-prone). Step 6a-2 verifies this first.
7. **Missing codecs are an expected situation, not a bug.** The app must say so honestly (wording in 6b-6 and 6d).

## Removed planning documents (v0.4.2)

The prompt specifications and progress logs of Prompts 5 to 11 (`docs/PROMPT_*_SPEC.md` and `docs/PROMPT_*_PROGRESS.md`) and `docs/SYSTEM_MANAGER_UI_TEXT.md` were working material for the AI coding agent. The old root file `PROGRESS.md` (a status log that stopped at v0.3.0) was removed too, because the release notes in `docs/releases/`, this file and the README now cover what it did. They were deleted after release v0.4.2 and can still be read in the git history, for example with `git show 1fce0df:docs/PROMPT_5_SPEC.md` and `git show 2e57ad1:PROGRESS.md`.

## Bundled font: Vazirmatn (for Secure Notes, 2026-11-22)

- **Decision:** ERX Tools bundles the Vazirmatn variable font (`Vazirmatn-VariableFont_wght.ttf`, downloaded from Google Fonts) in `src/assets/fonts/vazirmatn/`. The license file `OFL.txt` (SIL Open Font License 1.1) is stored next to it. Copyright: Copyright 2015 The Vazirmatn Project Authors (https://github.com/rastikerdar/vazirmatn). No Reserved Font Name is declared.
- **Used exactly as downloaded.** The font file and `OFL.txt` are not edited, converted, renamed or subset. `.gitattributes` keeps git from changing their bytes.
- **Local only.** The font is loaded only from inside the app (no CDN, no internet). The CSP already allows it: `font-src 'self'`.
- **Who uses it.** Today only the new Secure Notes tool is meant to use it, through the CSS variable `--font-notes`. Other tools keep the system font.
- **No checkbox characters.** The font has no checkbox characters (the square ballot box characters). If checklists are built later, the boxes must be drawn with CSS or SVG.
- **To do later (release docs):** add the license notice to `THIRD_PARTY_LICENSES.md` through `scripts/gen-third-party-js.mjs` and to the README Credits.

## Secure Notes: leak experiment with the canary lab (2026-11-22)

- **Setup.** A small separate Tauri app (the "canary lab", kept outside the repository in `C:\dev\erxtools-testdata\canary-lab`, not committed) opened a notes-like window with a title field, a body field and a search field. Unique canary strings were typed (title) and pasted (body, search). The scanner `scripts/canary-scan.mjs` then searched `%APPDATA%`, `%LOCALAPPDATA%` and the temp folder, for the canary in UTF-8, UTF-16LE, JSON-escaped and URL-encoded form. One PC, Windows 11, WebView2 157.0.4341.60.
- **Positive control.** The scanner found a canary that was written on purpose into Local Storage and IndexedDB (both encodings).
- **A, default window with no protection:** the pasted body text was found in `EBWebView\Default\Web Data` after Lock and after quitting. This is a real leak. Autofill was on in this round, which fits but is not proven as the cause.
- **C, incognito + own random data folder (autofill still on):** no hit while the window was open, after the window was closed (folder deleted after 2 tries) and after quitting.
- **E, C + autofill off + text-field attributes off + password save off + right-click menu off + browser shortcut keys off:** no hit. A read-back of the WebView2 settings confirmed that they were applied.
- **K, E and then a hard kill (Stop-Process):** no hit. The folder left behind had no canary and was removed at the next start.
- **D, E + content protection:** the window disappeared from screenshots taken with Win+Shift+S and with PrintScreen (it was removed, not black); typing worked. No scan was run in this round.
- **Not run:** round B (incognito only), a round with only the own data folder, and the abort ("Crash now") button.
- **Decision.** The Secure Notes window will be a separate window with its own label, one at a time, created from an async command and kept hidden until its settings are applied. It uses incognito mode, an own random data folder `erx-notes-web-<16 hex>` in the temp folder (deleted when the window closes, when the app exits and at the next start), autofill off, password save off, right-click menu off, browser shortcut keys off, DevTools off and content protection on. The same safety check as in the lab (direct child of the temp folder, fixed prefix, exact hex, no link) guards every delete.
- **Limits (not tested or not known).** We do not know which single measure is effective: round C kept autofill on and still showed no hit. The scans with the window open were incomplete because Windows held a few files open (LOCK files, Cookies). One PC, one WebView2 version, one typing sample. Deleting a folder does not wipe disk blocks. Screenshot protection was tested with two Windows methods only; screen recording, Windows Recall and remote-control tools were not tested. After a hard kill the temp folder stays until the next start. The default WebView2 profile of the main window (`%LOCALAPPDATA%\com.erxtools.windows\EBWebView`, about 299 MB in our test) is a different folder and is not used by Secure Notes.


## Secure Notes: window, hardening and cleanup decisions (v0.5.0)

- **One window at a time.** A named mutex (`Local\ERXTools.SecureNotes.Instance.v1`) is taken by the process that opens Secure Notes; a second request while one is open is refused. The mutex is a kernel object and needs no cleanup after a crash: it disappears with the process.
- **Fail-closed open flow.** The window is created hidden. Profile folder creation, in-private mode, the four WebView2 settings (autofill, password save, context menus, accelerator keys) and their read-back all run before the window is shown. If any step fails or a read-back value is wrong, the window and its profile folder are removed and the open is refused. DevTools stays off.
- **Window label and lifecycle.** The window has its own label and is created from an async command. It is kept hidden until hardening is verified. On close, the profile folder is deleted.
- **Profile folder safety.** The own data folder is `erx-notes-web-<16 hex>` directly under the temp folder. Deletion only happens after three checks: direct child of the temp folder, the fixed prefix, and exactly 16 lower-case hex characters. Links are refused. The same check guards the sweep at exit and at the next start, so a crash cannot make the app delete an arbitrary folder.
- **Stale profile sweep.** At exit and at the next start every `erx-notes-web-*` folder under the temp folder is removed, subject to the safety check above. A hard kill leaves the folder until the next start.
- **Clipboard.** Words are copied by Rust, never by the web page. Rust writes the text plus three marker formats (clipboard history, cloud clipboard and clipboard monitors are asked to skip it). The text is removed after 30 seconds only if the clipboard still holds our own write (sequence number unchanged), and at exit. Honest limits: any program can read the clipboard while the text is on it; the markers are a Windows convention, not a guarantee; whether history really skips is proven by hand with Win+V.
- **No frontend dialog capability.** The notes window has no dialog permission. Export and import dialogs run in Rust and paths are passed to the frontend.
- **Exit save.** The window saves on close and on exit; the last edit can still be lost in a crash, because only committed saves are on disk.
- **Limitations recorded.** One PC and one WebView2 version were tested for the leak experiment; deleting a folder does not wipe disk blocks; screenshot protection was tested with Win+Shift+S and PrintScreen only; screen recording, Windows Recall and remote-control tools were not tested; the clipboard marker behaviour is proven by hand, not by unit tests.
- **Version consistency.** The app version lives in five places (`package.json`, `package-lock.json`, `Cargo.toml`, `tauri.conf.json`, `Cargo.lock`) and `cargo test version_is_consistent` guards three of them.

## Secure Notes: export and import passphrase (v0.5.1)

- **Problem.** In v0.5.0 every `.erxnote` export (a single note and export-all) was encrypted with one fixed passphrase built into the program (`erx-notes-export-default`). Anyone with such a file could open it, so the files were effectively unprotected. v0.5.1 fixes this. The fixed passphrase is never used for writing again.
- **Target behavior.** A single note can be exported as `txt`, `md` or `erxnote`. After choosing `erxnote` the user picks either "Use current Secure Notes password" (the current notebook words, typed again and checked against the notebook file) or a new set of words generated for this file. Export-all (the backup in Settings) gets the same choice; it is `erxnote` only, there is no `txt` or `md` export-all.
- **G1 - notebook words are not kept in memory (D1).** After unlock the app does not keep the notebook words. Therefore the "current words" export makes the user type them again, and import opens only old v0.5.0 files at once; every other encrypted file asks for its words. Rejected: D2 (keep the words in memory until lock or exit, so that current-words files could open automatically), because it keeps the words in memory longer; D3 (reuse the notebook header and keys for exports), because it breaks "a fresh data key for every file". "Default passphrase" always means the current notebook passphrase.
- **G2 - export-all has the same choice.** Required, because otherwise the fixed passphrase would still be used for new exports.
- **G3 - export words are generated.** The words are made in Rust (5 to 12 words), the user never types a custom set. The same words UI rules as the Vault and the notebook apply: a copy button, and a blinking message with a timer that says the copied words are cleared from the clipboard after 30 seconds. Fewer than 8 words show a warning but are allowed.
- **G4 - flag bit, not a new version.** `FORMAT_VERSION` stays 1. New exports set the header flag bit `FLAG_USER_PASSPHRASE = 0x0001`. The flag is only a hint: opening always decides by checking the words, and a changed flag breaks the commitment tag. Notebook files always write flags 0. v0.5.0 refuses the flag bit, so it shows "needs a different version" for a new export.
- **G5 - old constant is read-only.** The old passphrase stays in the code as `LEGACY_EXPORT_PASSPHRASE`, only to open v0.5.0 exports. The app tells the user to export again and delete the old file.
- **Rust decisions (Phase 2).**
  - `txt` and `md` exports take no passphrase arguments; passing any is `data_invalid`, so a UI bug cannot make a plain file look encrypted.
  - Every `notes_export_note` and `notes_export_all` call wipes the export-words session, on success, cancel and error. After any such call the UI starts the words flow again.
  - The typed current words are dropped in Rust before the save dialog opens. The export key derivation is tuned once per export (about 1 second), only for `erxnote`.
  - Export files are written atomically: a temporary file `<name>.<8 hex>.erxtmp` next to the target, synced, read back, renamed over the target, removed on every normal failure.
  - A file that waits for its import words lives inside the session, so lock and exit wipe it. A wrong typed word list keeps the file waiting (retry allowed); a stale token, a lock or any other error forgets it. Import only adds notes; only id collisions get new ids.
  - Size limits on import: an encrypted file over `MAX_FILE_BYTES` (67,371,008 bytes) is `file_too_large`; a plain-text file over `MAX_NOTE_BODY_BYTES` (4 MiB) is `note_too_large`.
- **UI decisions (Phase 3).**
  - The export words use a separate `WordsPanel`. `CreateScreen` and `SettingsScreen` keep their own duplicated words UI and their own `CopyCountdown`; they were deliberately not refactored, to avoid regressions in working security flows (so there are three copies of `CopyCountdown`; listed in `NEXT.md`).
  - The export dialog and the import prompt are overlays inside the existing screens, not new top-level screens. The activity ping keeps working while they are open.
  - The notebook words wrappers (`generateWords`, `refreshWord`, `copyWords`, `confirmWordsSaved`, `retypeWords`, `clearWords`) are never used for export or import; export uses only the `export*` wrappers and import only `importNotes`, `importWithPassphrase` and `cancelImport`.
  - The export dialog never calls the export API itself; the parent passes a `run` function. The notes screen saves the pending editor edit before opening the dialog and again inside `run`, so a backup does not miss the last edit.
  - Wrong current words: the typed words are cleared from React state before the call and never kept; the user types them again. The same holds for the import prompt.
  - A failed export with new words restarts the whole words flow.
  - Wrong import words never close the prompt. Stale or hard errors close it and show a message in Settings. Cancel and unmount cancel the pending import.
  - Importing an old v0.5.0 file shows "This file used the built-in v0.5.0 passphrase. Re-export it and delete the old file." until the next restore or export starts (no timer).
- **Small UI decisions (Phase 4a).** The export button says "Use current Secure Notes password". The words panel keeps one width in the dialog (it no longer grows when the copy message appears). The import prompt shows moving stripes while the words are checked (display only; respects reduced motion). The progress stripes are not added to the export "current words" check or to export-all.
- **No focus trap.** The export dialog and the import prompt do not trap the Tab key; Tab can reach the page behind. The owner had no preference; recorded as a known limit.
- **Known wording inconsistency.** The export dialog button says "Secure Notes password", but the text under it, the label "Your notebook words" and the intro of the words panel still say "notebook words". Left as is; listed in `NEXT.md`.
- **Honest limits.**
  - The "current password" option is only as strong as the notebook words (5 words are about 64.6 bits).
  - Losing the export words loses the file. There is no recovery. Changing the notebook passphrase does not change older exports; importing an older export after a change needs the old words.
  - Export words of 5 to 7 words are allowed with a warning.
  - Old v0.5.0 `.erxnote` files stay effectively unprotected. v0.5.0 cannot open new exports.
  - The import prompt has no attempt limit; each guess costs about 1 second of key derivation, and the file is offline.
  - `txt` and `md` exports are plain text.
  - A crash during an export can leave a `*.erxtmp` file next to the target.
  - The Tauri commands and dialogs are covered by source-scan tests and manual tests only (there is no frontend test suite).
  - No professional security audit.
