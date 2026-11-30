# OpenBiohazard2 Go → Rust


## Scope of this document

The source of truth inspected for the migration is the existing project at `../OpenBiohazard2`. Its directory was not modified, reorganized, or copied into the Rust project. The Rust implementation covers the SDL2/OpenGL ES 2.0 renderer, PNG test mode, ADT decompression and reconstruction, BIN entry lookup, minimal RDT/RID camera metadata, RDT-to-background mapping, PNG diagnostics, and direct ADT texture upload.

## Current Go architecture

`main.go` is the application entry point. It validates the expected game-data directories through `resource.ValidateFilesExist`, locks the OS thread for GLFW/OpenGL, initializes GLFW, creates a `1024×768` window through `client.NewWindowHandler`, constructs the renderer and game state, then dispatches the state machine each frame.

The main runtime path is:

```text
main.go
├── resource.ValidateFilesExist()
├── client.WindowHandler
│   ├── GLFW window and desktop OpenGL 3.3 core context
│   └── keyboard/mouse input callbacks
├── render.InitRenderer()
│   ├── OpenGL function loading
│   ├── shader.ShaderSystem
│   ├── ViewSystem / SceneSystem
│   └── OpenGLRenderer
├── game.NewGame() and player setup
└── state handlers → RenderFrame()
```

The principal modules are:

| Go path | Responsibility | Planned Rust location | Migration status |
| --- | --- | --- | --- |
| `main.go` | Startup, game initialization, state dispatch | `src/main.rs`, `src/app.rs` | Bootstrap only |
| `client/windowhandler.go` | GLFW window, context, swap, resize, frame timing | `src/app.rs` plus a future `platform` module | SDL2 window, event loop, and Left/Right RDT camera navigation implemented |
| `client/inputhandler.go` | Key and mouse action mapping | `src/app.rs` for this stage; future `src/input.rs` | Escape/Quit and non-repeating arrow-key camera changes |
| `render/rendermain.go` | Renderer setup and frame orchestration | `src/graphics/renderer.rs` | Blue clear, textured rectangle, aspect-preserving resize, and transactional texture replacement |
| `render/opengl_renderer.go` | VAO/VBO/attributes, textures, draw calls | Future graphics modules | GLES2 VBO, UVs, PNG/ADT texture upload, two-triangle draw, and one active room texture |
| `shader/shader.go` | Shader file loading, compilation, linking | `src/graphics/renderer.rs` for this probe; future `src/graphics/shader.rs` | In-memory GLSL ES 1.00 texture shaders with compile/link error logs |
| `shader/shadersystem.go` | Program lifetime and uniform cache | Future `src/graphics/shader.rs` | Not started |
| `shader/openbiohazard2.vert` | Desktop GLSL vertex shader | Future GLES shader asset | Requires adaptation |
| `shader/openbiohazard2.frag` | Desktop GLSL fragment shader | Future GLES shader asset | Requires adaptation |
| `resource/` | Game-data paths, validation, image loading | Future `src/resource/` | Not started |
| `fileio/adt.go` | ADT stream decompression, background layout, render words, PNG conversion | `src/fileio/adt.rs`, `src/fileio/bitreader.rs` | ADT image path migrated; PNG channel edge case documented below |
| `fileio/bin.go` | BIN offset table and room-background stream extraction | `src/fileio/bin.rs` | Minimal indexed ADT entry reading migrated; TIM masks are not parsed |
| `fileio/bitreader.go`, `fileio/streamreader.go` | Bounded binary and bit reads | `src/fileio/bitreader.rs`, bounded `Read`/`Seek` in `bin.rs` | ADT bit reader and BIN range validation migrated |
| `fileio/rdt.go`, `fileio/rdt_rid.go`, `fileio/rdt_pri.go` | RDT header/offset table, camera RID records, PRI camera-mask counts | `src/fileio/rdt.rs` | Core header, camera positions/FOV, PRI count/bounds only; other RDT payloads and mask composition are not migrated |
| `fileio/rdt_lit.go` | 40-byte per-camera light records used by Go's environment lighting | Not migrated | Inspected; lighting does not affect selecting the 2D room background and remains outside this stage |
| Other `fileio/` modules | TIM, MD1, EMD, VAB, and other formats | Future modules | Not started |
| `state/`, `game/`, `world/`, `ui/` | Game state, simulation, collision, menus | Future matching Rust modules | Not started |

The Go dependency configuration is in `go.mod`: Go 1.23, `go-gl/gl`, `go-gl/glfw`, and `go-gl/mathgl`. The Rust bootstrap deliberately uses SDL2 for the platform layer and the `gl` crate for runtime function loading. No Go dependency is executed from Rust.

## Window, renderer, and shader findings

The existing `client/windowhandler.go` requests OpenGL 3.3 core, forward-compatible, through GLFW. It swaps buffers before polling events and closes when the mapped Escape action is active. The Rust bootstrap changes the window size to the stage requirement of `640×480`, requests `GLProfile::GLES` version `2.0` through SDL2, attempts SDL VSync with a non-fatal warning if unavailable, polls SDL events, handles `Esc` and `Quit`, and updates the viewport from the drawable framebuffer dimensions after resize.

The existing `render/rendermain.go` loads desktop OpenGL functions, sets a black clear color, enables depth testing, multisampling, and alpha blending, then initializes shaders and scene systems. The Rust renderer retains its blue clear and can select the original PNG probe or an ADT image. Both sources upload RGBA with `glTexImage2D` and draw a UV-mapped rectangle as six VBO vertices. The GLSL ES 1.00 fragment shader samples it with `texture2D`; filtering and clamp-to-edge parameters support non-power-of-two dimensions in GLES 2.0. The viewport-fit scale preserves the image aspect ratio. For RDT mode, only the initial camera is decoded before entering the event loop; subsequent backgrounds decode only on a Left/Right key press. A replacement GPU texture is fully created before the renderer swaps out the previous one, so decode or upload errors keep the current camera visible. The GPU texture and VBO are deleted when their owners are dropped. No VAO or desktop-only API is used.

The current Go shaders are not portable to the requested GLES 2.0 profile without changes. They declare `#version 410`, use desktop shader interfaces such as `layout` and `out`, and rely on operations such as matrix inversion. The Rust texture probe uses GLSL ES 1.00 syntax (`attribute`, `varying`, `texture2D`, `gl_FragColor`) and a fragment precision declaration. It logs compile and link info logs on failure. The Go shaders remain unported.

The Go renderer also assumes desktop OpenGL objects and functions. In particular, VAO use, shader interfaces, multisampling, and the complete texture/depth pipeline need an explicit GLES compatibility pass. VAOs may require an extension on GLES 2.0, so they must not be treated as available until the runtime extension string is checked or the renderer is written around VBO state without them.

## Platform decision

The Pi Zero 2 W hardware specification lists a quad-core Cortex-A53 at 1 GHz, 512 MB of SDRAM, and OpenGL ES 1.1/2.0 graphics. The intended headless display path is SDL2 with KMSDRM/EGL, selected at runtime with `SDL_VIDEODRIVER=kmsdrm`. Mesa's VC4 driver supports GLES2 on Raspberry Pi 0–3. The application prints `GL_VENDOR`, `GL_RENDERER`, `GL_VERSION`, and `GL_SHADING_LANGUAGE_VERSION`. Acceleration reporting is a heuristic: known software strings (such as `llvmpipe`/`softpipe`) are labeled software, known GPU strings (such as `VC4`, `V3D`, or `VideoCore`) hardware, and other values undetermined.

WSL exposes both `DISPLAY` and `WAYLAND_DISPLAY` in the current environment, but SDL2 development packages, `pkg-config`, and a C linker are not installed. The Rust project links against SDL2 supplied by the operating system rather than embedding a second SDL build. This keeps the platform backend explicit: WSL can use its Wayland/X11 integration, while Raspberry Pi OS can supply the SDL2 build that exposes KMSDRM/EGL. The Pi instructions document the required DRM/GBM development packages and require an actual device test.

## ADT source analysis and migrated behavior

The Go code inspected read-only was `fileio/adt.go`, `fileio/bin.go`, `fileio/bitreader.go`, and `fileio/streamreader.go`; indirect behavior was followed into `resource/image16bit.go`, `resource/paths.go`, `game/roomscript.go`, `state/gamestate.go`, `render/texture.go`, `render/cameramask.go`, and `cmd/fileconv/fileconv.go`.

| Go function/behavior | Rust counterpart | Notes |
| --- | --- | --- |
| `LoadADTFile`, `LoadADTStream` | `load_adt_file`, `decode_adt_stream`, `decode_adt_bytes` | Contextual `Result` errors, compressed-input and output caps |
| `unpackADT`, `initUnpackBlock`, `readBinaryNumber`, `BitReader` | `unpack_adt`, `initialize_unpack_block`, `BitReader` | MSB-first bit stream after the first four bytes; dynamic Huffman tables and a 16 KiB LZ ring |
| `restoreImage` | `reconstruct_image` | Packed 256×240 left region plus two interleaved 64-pixel-wide regions on the right, reconstructed as 320×240 row-major words |
| `ConvertToRenderData` | `AdtImage::pixels` | Flat row-major 16-bit A1B5G5R5 words |
| `ConvertToPNG` | `AdtImage::write_png` / `to_diagnostic_rgba` | Diagnostic conversion matches Go's exported PNG behavior, including its signed 5-bit parsing quirk |
| `resource.convert16BitColor` | `AdtImage::to_rgba` | Runtime texture conversion: each 5-bit channel is multiplied by 8; an all-zero word is transparent |
| `LoadBINFile`, `LoadBIN` | `BinArchive::open` | Reads a bounded offset table, preserves empty slots, validates monotonically ordered offsets and file bounds |
| `ExtractRoomBackground` | `BinArchive::entry`, `decode_adt_entry` | Extracts and decodes the ADT part only; the trailing TIM mask is deliberately not parsed |
| `GetBackgroundImageNumber` | `RoomIdentity::background_image_index` and `--rdt` | Go computes `((stage - 1) * 512) + (room * 16) + camera`; Rust parses stage/room/player from `ROOM%01d%02x%01d.RDT` and applies that exact formula |

## RDT room and camera data

The read-only Go analysis covered `fileio/rdt.go`, `fileio/rdt_rid.go`, `fileio/rdt_pri.go`, and `fileio/rdt_lit.go`, plus the call sites in `game/roomscript.go` and `state/gamestate.go`, the RDT filename constant in `resource/paths.go`, and BIN extraction in `fileio/bin.go`. `rdt_lit.go` stores 40 bytes of per-camera light settings and Go applies those when building its environment light; Rust does not yet need those values to select or display the 2D background. Go `LoadRDTFile` loads many unrelated sections as well; this Rust stage intentionally migrates only the fields needed to identify and inspect room cameras.

An RDT begins with an 8-byte count header followed by 23 little-endian `u32` offsets, for a 100-byte core header. The RID offset is the eighth offset field (byte 36 from the start of the file). Each camera RID record is 32 bytes: flags and screen distance (`u16`), camera-from and camera-to XYZ (`i32` each), and a mask/PRI offset (`u32`). Rust bounds-checks the entire table, validates all nonzero section offsets against file length, and caps RDT input at 16 MiB. It follows each non-sentinel PRI pointer far enough to validate its header and relative-offset table and report its declared mask count; it does not decode mask rectangles or compose TIM masks.

Go computes FOV using `distance = DistanceToScreen >> 7` and `2 * atan(120 / distance)` in degrees for the game's 320×240 backgrounds. Rust follows that calculation and reports the raw fixed-point screen-distance field, coordinates, FOV, mask count, and camera index. The `ROOM%01d%02x%01d.RDT` filename identifies stage, room, and player. Go's `GameDef.GetBackgroundImageNumber` then maps it as `((stage - 1) * 512) + (room * 16) + camera`; Rust uses that same formula and refuses camera indices at or above the 16-entry per-room stride because those would collide with the next room's slots.

The real inspected file is `data/Pl0/Rdt/ROOM1000.RDT` (114,320 bytes). Its header declares 9 cameras and its RID table begins at offset 100. The filename identifies stage 1, room `0x00`, player 0, so the Go formula maps its cameras directly to `roomcut.bin` entries 0 through 8. Those entries exist in the actual `data/Common/bin/roomcut.bin`; Rust successfully decodes all nine as 320×240 backgrounds. Entries 0–6 have 229,920 bytes of decompressed ADT payload, including trailing mask data; entries 7–8 have 163,840 bytes. The texture path reconstructs the 320×240 background in each case, while mask composition remains unimplemented. The actual directory capitalization is `Rdt`; it was not renamed to match the Go `RDP` path constant.

Go's own `LoadRDTFile` was run against this same RDT in a disposable container with the original Go tree mounted read-only. Go and Rust agree on all nine RID camera positions, FOV (59.963276 degrees), PRI offsets, and declared mask counts. Every camera has a raw screen-distance value of 26,684 (`>> 7` gives 208); flags are zero except camera 8, whose flag is 1. The camera table is:

| Camera | From XYZ | To XYZ | PRI offset | Masks | `roomcut.bin` slot |
| ---: | --- | --- | ---: | ---: | ---: |
| 0 | (11268, -2664, -3600) | (22356, -2466, 522) | 1252 | 32 | 0 |
| 1 | (10512, -4428, -8478) | (14328, 360, 8046) | 1632 | 47 | 1 |
| 2 | (2610, -4428, -7974) | (6246, 360, 7992) | 2128 | 51 | 2 |
| 3 | (-1206, -4428, -8766) | (-4554, 234, 5490) | 2688 | 39 | 3 |
| 4 | (-9342, -4428, -8280) | (-12834, 108, 4950) | 3048 | 34 | 4 |
| 5 | (-14958, -4752, -10278) | (-20736, -54, 2592) | 3384 | 18 | 5 |
| 6 | (-15624, -3024, -16722) | (-20502, -882, 3006) | 3580 | 17 | 6 |
| 7 | (-15318, -3132, -4968) | (-18846, -2592, -16722) | 3752 | 0 (PRI sentinel) | 7 |
| 8 | (-12996, -3006, -16020) | (-18324, -2844, -20898) | 3756 | 0 (PRI sentinel) | 8 |

Use `--rdt PATH` to list cameras without starting SDL. `--rdt PATH CAMERA [ROOMCUT.BIN]` selects and renders the formula-derived background through the existing ADT decoder and renderer. `--decode-rdt PATH CAMERA OUTPUT.PNG [ROOMCUT.BIN]` exercises the same selection and exports a diagnostic PNG without requiring a graphics context. The default archive is `data/Common/bin/roomcut.bin`; the user can override it explicitly. An RDT whose basename does not match Go's filename pattern can still be listed, but Rust will not guess its room identity or map it to a BIN image.

The ADT stream has a four-byte prefix, then bit-packed blocks. Each nonzero block gives a decoded-symbol count and initializes three Huffman tables; literal symbols emit bytes, while larger symbols select an LZ back-reference length and distance. A zero-length block terminates the stream. Output bytes form little-endian 16-bit words. Rust rejects truncated bitstreams, malformed code tables, impossible run lengths, overlarge offsets, and output beyond configured limits instead of relying on unchecked Go reads. It requires enough output for the 320×240 background and retains any trailing payload in `raw_data` for diagnostics.

The installed game-data tree was inspected without renaming or copying proprietary files. It contains `data/Common/bin/`, `data/Common/Data/`, `data/Common/file/`, `data/Pl0/Rdt/`, and `data/Pl1/Rdt/`. The actual capitalization is `Data` and `Rdt`; the Go path constants `Common/DATP` and `RDP` do not match this installation and were not substituted or renamed. Standalone ADTs and BIN resources both exist. Two real resources were decoded:

| Resource | On-disk details | Decoded result |
| --- | --- | --- |
| `data/Common/Data/Title_bg.adt` | 29,675 compressed bytes | 163,840 decoded bytes (81,920 words); 320×240 image |
| `data/Common/bin/roomcut.bin`, entry 0 | Archive is 71,948,686 bytes; table has 3,584 slots; entry offset 14,336 and length 78,083 | 229,920 decoded bytes (114,960 words), including 66,080 bytes after the 163,840-byte background; 320×240 image |

For the BIN image, Go's formula maps slot 0 to stage 1, room 0, camera 0. The first 163,840 bytes are the packed background; Go treats subsequent bytes as a TIM image mask. Rust currently decodes and retains that trailing data but does not parse the TIM mask. The mask is not required to validate or display the extracted background.

### Go/Rust comparison and color behavior

The Go decoder was executed from a temporary Go container with the Go repository mounted read-only. For both the standalone ADT and `roomcut.bin` entry 0, Rust and Go produced byte-identical decompressed payloads and byte-identical reconstructed 16-bit pixel arrays (76,800 image words each). The diagnostic PNGs are also pixel-identical when Rust's diagnostic conversion reproduces Go's `ConvertToPNG` behavior.

That diagnostic helper has a bug: it parses each 5-bit channel with `strconv.ParseInt(..., bitSize=5)`, whose signed range ends at 15. Values 16–31 therefore saturate to 15 after the ignored range error. The runtime Go rendering path uses `resource.convert16BitColor`, which correctly multiplies all 0–31 channel values by 8 and makes only the all-zero source word transparent. Rust preserves both behaviors explicitly: `write_png` reproduces the legacy Go diagnostic output for comparison, while `to_rgba` follows the runtime renderer for OpenGL upload. Thus the diagnostic PNG intentionally differs in some channel values from the live texture; this is a compatibility choice, not a decompression mismatch.

## Rust files for the current stage

| File | Purpose |
| --- | --- |
| `Cargo.toml` | Rust package metadata, SDL2/OpenGL function loading, and pure-Rust PNG decoding |
| `Cargo.lock` | Locked dependency versions generated by Cargo |
| `src/main.rs` | Process entry point, ADT/PNG modes, RDT camera listing/selection, and top-level error reporting |
| `src/app.rs` | SDL2 initialization, GLES 2.0 context, event loop, camera selection, GL context details, and acceleration assessment |
| `src/graphics/mod.rs` | Graphics module boundary |
| `src/graphics/renderer.rs` | GLSL ES 1.00 compile/link, VBO/UV setup, aspect-preserving viewport fit, blue clear, rectangle draw, and safe texture replacement |
| `src/graphics/texture.rs` | PNG decode and shared RGBA texture upload, GLES2-compatible formats, texture lifetime |
| `src/fileio/mod.rs` | ADT/BIN/RDT module boundary |
| `src/fileio/bitreader.rs` | Checked MSB-first bit reads and Go-style prefix number |
| `src/fileio/adt.rs` | ADT decompression, 320×240 reconstruction, runtime RGBA conversion, diagnostic PNG output |
| `src/fileio/bin.rs` | Checked BIN offset table and bounded ADT-entry stream |
| `src/fileio/rdt.rs` | Bounded RDT core/RID/PRI metadata reader, filename identity, Go camera-to-BIN mapping, and lazy selected-camera loading |
| `assets/test_texture.png` | Non-proprietary 320×180 RGBA test image with transparency and orientation colors |
| `README.md` | Build/run instructions, Pi notes, and stage boundary |
| `docs/MIGRATION.md` | Go analysis, module mapping, portability findings, and validation report |

Game data is present only in the user's local ignored `data/` directory. No proprietary files or extracted images are tracked. The PNG test pattern remains available with the default no-argument mode or `--png`.

## Validation report

The Rust validation was executed in a disposable `rust:latest` container with build tools, SDL2 development packages, `rustfmt`, and Clippy installed. Cargo artifacts were written under the ignored workspace `target/` directory. The Go comparison used a separate temporary container with the original Go repository mounted read-only. Diagnostic PNGs were written under ignored `target/diagnostics/`.

| Command | Result |
| --- | --- |
| `cargo fmt --check` | Passed |
| `cargo check` | Passed |
| `cargo clippy -- -D warnings` | Passed, no warnings |
| `cargo test` | Passed: 20 unit tests, including truncated RDT/RID/PRI data, invalid offsets and camera indices, filename parsing, Go mapping, and camera cycling |
| `cargo build --release` | Passed |
| Rust decode: `roomcut.bin` entry 0 | Passed: 320×240; 229,920 raw bytes; diagnostic PNG created |
| Rust decode: `Title_bg.adt` | Passed: 320×240; 163,840 raw bytes; diagnostic PNG created |
| Go/Rust raw payload and reconstructed 16-bit comparison | Passed for both resources: exact byte equality |
| Go/Rust diagnostic PNG pixel comparison | Passed for both resources after mirroring Go `ConvertToPNG` channel clamping |
| RDT camera comparison with Go `LoadRDTFile` | Passed for all 9 cameras: position, FOV `59.963276°`, PRI offsets, and mask counts match |
| Rust `--rdt data/Pl0/Rdt/ROOM1000.RDT` | Passed: lists all 9 cameras and maps them to entries 0–8; arrows navigate that set with wraparound |
| Rust `--decode-rdt` for ROOM1000 cameras 0–8 | Passed in the SDL2 runtime container: all nine mapped BIN entries decode to 320×240 PNGs; entries 0–6 yield 229,920 raw bytes and entries 7–8 yield 163,840 bytes. The prior Go/Rust byte comparison specifically covered entry 0. |
| Variable-count RDT inspection | Passed: `ROOM1010.RDT` has 13 cameras (entries 16–28); `ROOM30C0.RDT` has 17 records, with the 16 uniquely mapped cameras at entries 1216–1231; its record 16 is intentionally not selectable because it aliases the next room under Go's 16-slot stride |
| Rust `--decode-rdt data/Pl0/Rdt/ROOM30C0.RDT 0` | Passed: camera 0 maps to entry 1216 and decodes to 320×240 |
| SDL/OpenGL ES runtime for camera switching on Raspberry Pi | Not run in this environment; this turn had no Pi/KMSDRM display attached |
| GL driver/context strings | Previously confirmed by the user on Pi for the existing ADT render path: OpenGL ES 2.0 and Broadcom VC4; arrow-key switching still needs an end-to-end Pi run |

The CLI and pixel data were validated without a graphics context. The existing renderer was already confirmed by the user on the Pi using a direct `roomcut.bin` entry. The new `--rdt` camera-selection route needs the Pi run below to confirm its end-to-end SDL/GLES presentation.

### `sdl2-sys` UTF-8 build failure

The reported `sdl2-sys` UTF-8 failure was not reproduced in the Rust validation container. The project uses `sdl2-sys 0.38.0`; its Linux build script converts the output of `cc -dumpversion` with `std::str::from_utf8(...).unwrap()` (in the Cargo registry copy of `sdl2-sys/build.rs`). Non-UTF-8 compiler output can therefore panic inside that dependency before project tests run. This is separate from the RDT parser and is not patched in the repository. In the current container, the compiler version output is ordinary ASCII and the tests proceed. If it recurs on the Pi, capture `LC_ALL=C cc -dumpversion` and `cargo test -vv` output; the exact compiler wrapper/locale then determines whether upgrading or patching the dependency is appropriate. The WSL host used here also lacks `cc` and `pkg-config`, so its direct Cargo build cannot reach this dependency code.

## Etapa 6 — runtime camera switching

The SDL event loop now handles non-repeating Left/Right key-down events only in RDT camera mode. Navigation wraps around the cameras that have a unique slot under Go's 16-entry-per-room mapping; Escape and window-close behavior remain unchanged. The initial camera still comes from `--rdt RDT CAMERA [ROOMCUT.BIN]` and is validated against both the RDT camera list and the roomcut formula before the BIN is opened. For each key press, the session decodes only the target ADT. It does not pre-decode or cache the room's other backgrounds, and it does no decode work in the frame loop.

Texture replacement is transactional: RGBA conversion and GL allocation/upload complete into a temporary texture before the renderer replaces its active texture. A decode, dimension, or GL upload error is reported to stderr and leaves the previous texture and current-camera index intact. During the brief replacement operation the old and candidate GPU textures coexist; each room background is only 320×240, and no per-camera texture cache is retained. Camera changes print the selected camera/count, derived BIN entry and byte range, RDT coordinates, FOV, and mask count.

The real `data/Pl0/Rdt/ROOM1000.RDT` has 9 cameras. All nine corresponding `roomcut.bin` entries (0–8) were decoded successfully as 320×240 images using the current Rust session path. `ROOM1010.RDT` has 13 cameras, confirming the selection count is not fixed at 9. The inspected `ROOM30C0.RDT` has 17 camera records. Its indices 0–15 map to entries 1216–1231; camera 16 is displayed as `roomcut entry=unavailable` and excluded from arrow navigation because it collides with the next room's first slot under the confirmed Go formula. Across the local `data/Pl0/Rdt/` folder, 250 RDT files were found, with camera counts from 2 to 17; no fixed count is assumed.

The pure index-cycle tests cover forward wrap from camera 8 to 0, reverse wrap from 0 to 8, single-camera rooms, zero counts, and invalid current indices. The runtime Pi test remains necessary to verify that SDL delivers the arrow keys in KMSDRM and that each uploaded image appears on the VC4 display. Use:

```bash
SDL_VIDEODRIVER=kmsdrm ./target/release/openbiohazard2-rust --rdt data/Pl0/Rdt/ROOM1000.RDT 0
```

Press Left/Right and observe the terminal's camera/entry logs; press Escape to exit. The previously confirmed GLES2 renderer and VC4 context are reused. No Go source, game data, or generated diagnostic PNG is modified or tracked.

## Etapa 7 — static PLD geometry overlay

### Go analysis and real resource

The read-only Go review covered `fileio/pld.go`, `fileio/edd.go`, `fileio/emr.go`, `fileio/md1.go`, `fileio/tim.go`, `fileio/streamreader.go`, `geometry/md1geometry.go`, `geometry/triangle.go`, `geometry/quad.go`, `render/AnimatedEntity.go`, `render/animation.go`, `render/camera.go`, `render/viewsystem.go`, `render/constants.go`, `render/rendermain.go`, `game/player.go`, `game/debug.go`, `main.go`, and the GLSL files under `shader/`. The `cmd/modeldumper` utility was run against the original PLD with the Go tree mounted read-only in a disposable Go container.

The user's real `data/Pl0/PLD/PL00.PLD` is 145,304 bytes. Its directory has four sections in this order: EDD at byte 8, EMR at 1,436, MD1 at 25,052, and TIM at 45,416; the directory itself begins at byte 145,288. The Go reader identifies 15 EMR bones, 15 MD1 mesh components, 293 animation frames, 10 EDD pose entries, and a 384×256 TIM with three palettes. This verifies the PL00 resource structure for this installed PC edition only; it does not establish compatibility with every regional or release variant.

Go reports 187 triangles and 267 quads across the 15 MD1 components. Following the Go neutral-pose hierarchy and the Go quad split yields 721 triangles and 2,163 expanded triangle-list vertices. A separate comparison over the Go dumper's indexed geometry and the Rust loader produced the same neutral-pose bounds: min `[-267, -3044, -559]`, max `[290, -7, 559]`. This checks indexed vertex selection, neutral hierarchy translations, and triangle/quad expansion for this file. It does not compare animated poses or texture sampling.

One PL00 MD1 header declares a section length of 13,848 bytes even though its referenced object regions continue through the MD1-to-TIM boundary. Rust follows the PLD directory and bounds MD1 reads by the next section offset, validates each referenced range against that boundary, and does not trust the smaller internal length as the section extent. This behavior is based on the observed resource and Go loader layout; more PLD variants still need inspection.

### Rust implementation and rendering

| Go implementation | Rust implementation | Migrated behavior |
| --- | --- | --- |
| `fileio.PLDFile` / PLD section directory | `fileio::pld::parse_static_pld`, `load_static_pld` | Bounded directory and section parsing; input limited to 32 MiB |
| `LoadEMRFile`, `EMROutput`, `ArmatureChildren`, `RelativePositionData` | `parse_neutral_skeleton`, `visit_skeleton` | Validated hierarchy, cycle/parent checks, cumulative neutral translations |
| `LoadMD1File`, component arrays, triangle/quad index records | `parse_md1` and bounded record helpers | Validated mesh tables and indices; expands indexed triangles and Go's quad split into one static position buffer |
| `render.buildComponentTransforms` with `Animation.CurPose == -1` | Neutral offsets in `StaticPldModel` | Static neutral pose only; EDD frames and rotations are not loaded for rendering |
| `render.camera` and `render.viewsystem` | `graphics::model_renderer::camera_mvp` | RDT camera From/To, Go's up vector, FOV, near/far values, and the aspect fit used by the existing background renderer |
| Existing renderer's camera background draw | `ModelRenderer` pass after the 2D draw | GLES2 / GLSL ES 1.00 solid-color shader, static VBO, depth testing, and a 16-bit SDL depth-buffer request |

The loader does not parse or upload PLD TIM palettes/textures, normals, material flags, EDD pose sequences, or animation rotations. The overlay uses a solid diagnostic color. It uses the source Go debug transform found in `game/debug.go` and `main.go`: position `(18800, 0, -3160)`, yaw `180°`. That known location is accepted only for `ROOM1000.RDT`; other room identities are rejected rather than receiving an invented transform. Camera switching reuses the model VBO and updates its matrix; it does not re-decode model data or rebuild the VBO per frame. The 2D renderer resets its vertex attribute binding before drawing the next background, since GLES2 attribute state is shared between the background and model passes.

Run the parser without SDL/OpenGL, then view the static overlay on the Pi:

```bash
./target/release/openbiohazard2-rust --inspect-pld data/Pl0/PLD/PL00.PLD
SDL_VIDEODRIVER=kmsdrm ./target/release/openbiohazard2-rust --rdt-model data/Pl0/Rdt/ROOM1000.RDT 0 data/Pl0/PLD/PL00.PLD
```

In the window, Left/Right select cameras and Escape exits. Startup logs report component/face/vertex counts, neutral bounds, the diagnostic placement, selected RDT camera and BIN entry, and the configured depth-buffer size. PRI/TIM masks are still needed for correct scenery occlusion, so the model can draw over foreground scenery.

### Etapa 7 validation and limitations

| Check | Result |
| --- | --- |
| Go `cmd/modeldumper` on `data/Pl0/PLD/PL00.PLD` | Passed: 15 components; 187 triangles, 267 quads; 15 bones; 293 animation frames; TIM 384×256, 3 palettes |
| Go indexed geometry vs Rust neutral expanded mesh | Passed for counts and bounds: 721 triangles, 2,163 expanded vertices, min `[-267,-3044,-559]`, max `[290,-7,559]` |
| `cargo fmt --check` | Passed |
| `cargo check` | Passed |
| `cargo clippy -- -D warnings` | Passed with no warnings |
| `cargo test` | Passed: 27 unit tests, including valid synthetic PLD geometry and malformed/truncated section, offset, index, and hierarchy cases |
| `cargo build --release` | Passed |
| Rust `--inspect-pld data/Pl0/PLD/PL00.PLD` | Passed; reports 15 components, 721 triangulated faces, and the neutral bounds above |
| SDL/OpenGL ES overlay on Raspberry Pi Zero 2 W | Not run here; no Pi/KMSDRM display is attached. The previously user-confirmed VC4/GLES2 base renderer is reused, but the new depth-tested model pass still needs visual verification on the Pi. |

CPU parsing and the Go geometry comparison show that PL00's static mesh is structurally valid and that its neutral hierarchy translation matches the Go output. They do not prove ideal framing on every camera or hardware depth-buffer behavior. PLD variants other than the installed `PL00.PLD`, animated poses, material/texture rendering, masks, and gameplay placement remain unverified or out of scope. No game files, generated diagnostic JSON/PNGs, or Go source changes are tracked.

## Etapas 8–11 — playable room

These stages turn the static overlay into a playable room. The Go tree was again used read-only as the behavioral reference.

| Go source | Rust | Behavior |
| --- | --- | --- |
| `fileio/tim.go` | `fileio/tim.rs` | 4/8-bit TIM, one palette per equal-width column band; 4-bit pixels take the palette of their byte's even column, exactly as Go |
| `fileio/md1.go`, `geometry/md1geometry.go` | `pld::parse_md1_geometry`, `pld::parse_pld` | Component-local corners with raw UV and texture page; UV = `(u + page&3 × width/palettes) / width`, `v / height`; quads expanded (v0,v1,v3),(v0,v2,v3) |
| `fileio/edd.go` | `pld::parse_edd` | Table count = first offset / 4; tables read back to back after the header as 32-bit LSB-first records (12-bit frame id, 20-bit flag) |
| `fileio/emr.go` | `pld::parse_emr_frames` | 12-byte frame header, then 12-bit LSB-first X/Y/Z angles per bone; only real bones are decoded |
| `render/animation.go` | `animation::Animation` | 30 ms per EDD entry, looping; pose `None` = Go pose −1 (neutral) |
| `render/AnimatedEntity.go` | `animation::bone_transforms`, `ModelRenderer::render` | parent × translate(relative) × Rx × Ry × Rz; one draw per MD1 component with its bone matrix; `model × bone × position` |
| `fileio/rdt_pri.go` | `rdt::parse_pri_masks` | Groups of 8-byte squares / 12-byte rectangles (zero u16 at +6 marks a rectangle) |
| `render/cameramask.go`, `Camera.NormalizeMaskDepth` | `graphics/mask_renderer.rs` | Background colors with the mask TIM's alpha per tile; tile depth = NDC z of `from + dir × depth × 32` |
| `fileio/rdt_sca.go`, `world/collision.go` | `world::parse_sca`, `world::check_collision` | Count−1 elements; shapes 0–3, 6–12; per-floor bit mask; ramps/stairs and box climbing |
| `fileio/rdt_rvd.go`, `world/cameraswitch.go` | `world::parse_rvd`, `world::CameraSwitches` | Up to 100 records ending in 0xFF×4; per-camera transition lists including Go's "last cam1 = 0" rule |
| `game/player.go`, `game/debug.go` | `world::Player`, `main::go_diagnostic_player_transform` | 4000/1000 units/s forward/backward, 100°/s turning, poses 0/1; Go's seven stage-1 debug start points |

### Intentional differences from Go

- **Animation actually advances.** Go's `updateTransforms` only rebuilds bone matrices when the pose number changes, so a walk cycle stays on its first frame. Rust rebuilds them every frame (15 bones).
- **No `gl_FragDepth` in GLES 2.0.** Go writes depth 1 for transparent mask pixels; Rust `discard`s them, which writes neither color nor depth.
- **Bad PRI data drops only that camera's masks** (with a warning) instead of failing the whole room.
- **Unknown or empty animation tables fall back to the neutral pose** instead of indexing out of range; floor numbers outside 0–31 never match a collision shape instead of panicking.
- **EMR frames past the bone count are not decoded.** Go reads `floor(remain × 8 / 12)` angle triples, more than the element holds, and never uses the extra ones.
- **Lighting is not applied.** Go multiplies the texture by the RDT LIT environment light; the model is shown at full texture brightness until LIT is migrated (done in Etapa 14).

### Validation

| Check | Result |
| --- | --- |
| `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` | Passed |
| `cargo test` | Passed: 45 tests, including TIM palette bands, LSB bitfields, a full synthetic PLD (EDD/EMR/MD1/TIM, page UV offset), animation timing, bone hierarchy rotation, PRI alpha composition and depth ordering, collision shapes, tank movement, ramps and RVD transition rules |
| GLES runtime smoke test | Passed under Xvfb with Mesa llvmpipe, using **synthetic** files only (a two-box textured figure, a one-camera room with one mask tile and one wall): shaders compile and link, the textured model animates while walking, and the mask tile hides the part of the model behind it |
| Real game data on the Pi | **Not run here** (no game files or Pi in this environment). Needs: `--inspect-pld data/Pl0/PLD/PL00.PLD`, then `--play data/Pl0/Rdt/ROOM1000.RDT 0 data/Pl0/PLD/PL00.PLD` with `SDL_VIDEODRIVER=kmsdrm` |

## Etapa 12 — doors and room transitions

| Go source | Rust | Behavior |
| --- | --- | --- |
| `fileio/rdt_scd.go` | `fileio/scd.rs` (`instruction_size`, `parse_script_doors`) | Init script at RDT offset index 16; u16 function table whose size is the first offset; Go's opcode size table |
| `script/scriptaot.go`, `fileio.ScriptInstrDoorAotSet(4p)` | `scd::door_aot_set`, `scd::door_aot_set_4p` | Opcodes 0x3B (32 bytes, rectangle) and 0x68 (40 bytes, four corners); AOT type must be 1 (door) |
| `world/aot.go`, `world/collision.go` `isPointInRectangle` | `scd::Door::contains`, `Gameplay::door_at_player` | Strictly inside the quad, either winding; first matching door |
| `game/gamemain.go` `HandleRoomSwitch`, `game/roomscript.go` `GetRoomFilename` | `app::change_room`, `Door::room_filename` | Stage = script stage + 1; `ROOM%01d%02X%01d.RDT` next to the current RDT; camera and position from the door |

### Intentional differences from Go

- **No script VM yet.** Go runs the init script through its VM. Rust scans every init-script function linearly and collects door instructions without evaluating conditions; a later instruction for the same AOT slot replaces the earlier one.
- **Door reach.** Go tests only the player's position. Most door areas overlap a wall, and in ROOM1010 the wall in front of the door back to ROOM1000 starts 21 units before the door area, so the position alone never reaches it. Rust also tests the point 300 units in front of the player: on the local data, doors reachable from free floor rise from 181/245 to 211/245.
- **Action button.** Go switches rooms as soon as the player stands in a door area. Rust waits for the action button (Space / Left Ctrl / controller A), as in the original game, so walking past a door does not change rooms.
- **Exit direction.** Go keeps the player's rotation. Rust applies `NextDir` as `NextDir × 360 / 4096` degrees. On the stage-1 doors (ROOM1000 ↔ 1010 ↔ 1020) this makes the player face away from the door they came out of.
- **Keys are not checked.** A door with a key id logs it and opens; the inventory is not migrated.
- **Unknown opcodes** stop the scan of that function with a warning instead of reading garbage.

### Validation

| Check | Result |
| --- | --- |
| `cargo test` | Passed: 51 tests, including synthetic SCD scripts (multiple functions, skipped instructions, AOT slot replacement, broken tables) and the door area test |
| Real data scan (local `data/Pl0/Rdt`) | 125 rooms, 245 doors: every destination RDT exists and every destination camera has a roomcut slot |
| Windows runtime | ROOM1000 loads with 1 door to ROOM1010 camera 0 at (-15332, 0, -11799) |

## Etapa 13 — script VM

| Go source | Rust | Behavior |
| --- | --- | --- |
| `fileio/rdt_scd.go` | `fileio/scd.rs` (`Script`, `instruction_size`, record decoders) | Init (RDT offset 16) and room (offset 17) scripts; u16 function table; byte offsets as program counters |
| `script/script.go`, `scriptthread.go` | `script::ScriptVm`, `Thread` | 20 threads, 4 levels × 8-entry if stack × 4 loop states; `RunScriptThread` / `RunScriptUntilBreakControlFlow` / `ShouldTerminate` / `JumpToNextLocationOnStack` |
| `script/scriptcontrolflow.go` | `ScriptVm::execute` | `IF`/`ELSE`/`END_IF`, `SLEEP`/`SLEEPING`, `FOR`/`FOR_END`, `SWITCH`/`CASE`/`DEFAULT`/`END_SWITCH`, `GOSUB`, `BREAK`; `GOTO` disabled as in Go |
| `script/scriptevent.go` | `evt_exec`, `EVT_END` | Thread start on a given or the first idle thread; return from `GOSUB` or thread end |
| `script/scriptcalculator.go` | `CHECK`, `SET_BIT`, `COMPARE`, `SAVE`, `COPY`, `CALC`, `CALC2`, `calculate` | Bit arrays and variables, persistent across rooms (Go `ScriptDef`) |
| `script/scriptaot.go`, `world/aot.go` | `script::aot::AotManager` | `AOT_SET(_4P)`, `DOOR_AOT_SET(_4P)`, `ITEM_AOT_SET(_4P)`, `AOT_RESET`; per-room lists of doors, items and triggers |
| `script/script.go` (`CutChg`, `WorkSet`, `PosSet`, `MemberSet`, `ScaIdSet`, `ObjModelSet`, `SceEmSet`), `scriptsprite.go` | `ScriptHost` (`Gameplay`) | Camera change (clamped), player position and rotation (member 15), object rotation, collision removal; sprites, enemies and objects are recorded for later stages |
| `state/gamestate.go` (`initScriptOnRoomLoad`, `runGameLoop`, `handleEventTrigger`) | `Gameplay::start_scripts`, `Gameplay::run_scripts` | Init script once on thread 0 function 0; room script on threads 0 (function 0) and 1 (function 1); `AOT_EVENT` (5) triggers run `EVT_EXEC(data[0], data[3])` |

Opcodes with an effect: `EVT_END`, `EVT_EXEC`, `IF_START`, `ELSE_START`, `END_IF`, `SLEEP`, `SLEEPING`, `FOR`, `FOR_END`, `SWITCH`, `END_SWITCH`, `GOSUB`, `BREAK`, `CHECK`, `SET_BIT`, `COMPARE`, `SAVE`, `COPY`, `CALC`, `CALC2`, `CUT_CHG`, `AOT_SET`, `AOT_SET_4P`, `OBJ_MODEL_SET`, `WORK_SET`, `POS_SET`, `MEMBER_SET`, `SCA_ID_SET`, `SCE_ESPR_ON`, `DOOR_AOT_SET`, `DOOR_AOT_SET_4P`, `SCE_EM_SET`, `AOT_RESET`, `ITEM_AOT_SET`, `ITEM_AOT_SET_4P`. Every other opcode is skipped, as in Go (including `EVT_NEXT`, `EVT_CHAIN`, `EVT_KILL`, `WHILE`, `DO`, `GOTO`, `CUT_OLD`, `CUT_AUTO`, `CUT_REPLACE`, `DIR_SET`, `AOT_ON`, `MEMBER_CMP` and the `PLC_*` commands).

### Intentional differences from Go

- **Byte-offset program counters.** Go copies each function into a map and stops copying at its first `EVT_END`, so code after an early `EVT_END` (inside `if`/`else`) is lost and the thread is terminated. Rust executes the raw bytes; relative jumps land on the same instructions.
- **Complete opcode lengths.** Go's size table lacks 39 RE2 opcodes (27, 28, 30, 31, 56, 69, 73, 74, 79, 85, 86, 112–121, 124–142). On the local data, room scripts use 56, 116, 117 and 133, and Go stops decoding there. Rust adds the RE2 lengths; they agree with every length Go defines and each resumes on a valid instruction.
- **`GOSUB` return keeps the caller's stack.** Go's `EVT_END` restores the stack index from the sub-function's if counter (read before leaving it), which empties the caller's stack; a `GOSUB` inside an `IF` with an `ELSE` then pops below zero (ROOM1110, 1150, 2040, 4030, 5000, 7020 and others). Rust restores it from the caller's level.
- **`CALC` value and `CALC2`.** Go reads `CALC`'s 16-bit value as one byte and decodes `CALC2` with the `CALC` layout. Rust reads the signed 16-bit value and uses the `CALC2` layout (operation, variable, source variable).
- **Errors stop one thread, not the game.** Go aborts on an empty stack, an unknown switch entry or an invalid calculator operation, and loops forever on `SLEEP 0`. Rust stops only that thread with a message, ends `SLEEP` at a count ≤ 0, leaves the value unchanged on division by zero and limits a thread to 10,000 instructions per script frame.
- **Room load resets the init threads.** Go keeps threads the init script left running and later runs them with the room script's data. Rust resets all threads between the two scripts.
- **One pass per script frame.** Go shares one 30 Hz accumulator across its thread loop, so at 60 fps only some threads run on a given frame. Rust runs every thread once per script frame.
- **Events start once.** Go calls `EVT_EXEC` on every frame the player stands in an `AOT_EVENT` area, restarting the event each frame. Rust starts it when the player enters the area.
- **AOT slots.** Go appends every `*_AOT_SET`; Rust replaces an entry of the same kind and slot (doors, items and triggers stay separate lists, as in Go). Treating the slot as shared across kinds removed doors in rooms such as ROOM1010, so it was not kept.
- **`SCA_ID_SET` removes exactly one shape.** Go removes from a copy of the slice header, which shifts the elements and duplicates the last one. Rust removes the shape with that SCA index. A non-zero flag (re-enable) is ignored, as in Go.

### Validation

| Check | Result |
| --- | --- |
| `cargo test` | Passed: 70 tests, including synthetic scripts for each opcode group (if/else, failed conditions, switch, for, gosub inside if/else, sleep timing, event threads, variables and calculator, player and collision effects, runaway and broken scripts, persistent flags) and the AOT slot rules |
| Real data, local `data/Pl0/Rdt` (125 rooms; init script, then 600 room-script frames at 60 fps) | No panic and no stopped thread. Doors: 273 (the Etapa 12 init-script scan found 245); 13 rooms gain doors set by the room script and 4 rooms lose doors placed inside conditions that are false with fresh flags. Also 174 items, 559 triggers, 28 sprites, 232 enemies, 397 objects; 26 collision shapes removed by scripts |
| Windows runtime | ROOM1000 loads with 1 door, 13 triggers and 6 enemies recorded |

## Etapa 14 — lighting

| Go source | Rust | Behavior |
| --- | --- | --- |
| `fileio/rdt_lit.go` (`LITCameraLight`, `LoadRDT_LIT`) | `fileio/lit.rs` (`CameraLight`, `camera_light`) | RDT offset index 9; one 40-byte record per camera: 2×u16 type, 3 RGB light colours, ambient RGB, 3 positions (3×i16), 3 brightness u16 |
| `render/room.go` `BuildEnvironmentLight`, `state/gamestate.go` (light per camera) | `graphics::model_renderer::ModelLight`, `ModelScene::set_camera` | Light chosen from the active camera; every camera change (initial, RVD, script `CUT_CHG`, resize, room change) goes through `set_camera` |
| `shader/openbiohazard2.frag` `renderEntity` (`texture.rgb × envLight`) | model fragment shader (`texture.rgb × v_light`) | Texture modulated by the light; computed per vertex in the vertex shader |
| `fileio/md1.go` normal records | `pld::read_normals`, `ModelVertex::normal` | MD1 normals (same 8-byte layout as vertices) expanded per corner, normalised; 2106 of 2163 PL00 corners point away from their component centre |

### Intentional differences from Go

- **PlayStation colour scale.** Go divides LIT colours by 255. LIT values are PlayStation texture-modulation colours, where 128 leaves the texel unchanged: 79 % of the 1253 cameras have an ambient of 64–95. Rust divides by 128 and lets the light reach 2× (PlayStation saturation). With Go's scale the player is drawn at 28 % brightness on average.
- **Point lights.** Go reads the three LIT point lights and does not use them. Rust adds them per vertex: colour / 128 × Lambert term (MD1 normal) × linear falloff that reaches zero at `brightness` world units. Positions are world coordinates (e.g. ROOM1000 camera 0: (23800, −2000, −420)); brightness values of 100–24000 match room distances. The exact PlayStation falloff is not documented; this is an approximation. The two light-type words are read but not interpreted.
- **Per-vertex lighting.** Chosen for the Pi Zero 2 W: the fragment shader stays one texture fetch and one multiply.
- **Missing LIT record.** The camera falls back to full brightness with a warning instead of failing.

### Validation

| Check | Result |
| --- | --- |
| `cargo test` | Passed: 74 tests, including the 40-byte LIT layout, PlayStation-scale ambient, Lambert/falloff, saturation at 2× |
| Real data (local `data/Pl0/Rdt`, temporary probe) | 125 rooms, 1253 cameras: every camera has a readable LIT record. PL00 placed at each camera target: average light 0.634 (Go: 0.279); 7 cameras stay below 0.15 because their ambient is near 0 and no point light reaches the target |
| Windows runtime (GTX 1660 SUPER, OpenGL 4.6) | ROOM1000 loads, model shader compiles and links with the new attributes and uniforms |
| Pi Zero 2 W | Not run here |

## Etapa 15 — items and room objects

| Go source | Rust | Behavior |
| --- | --- | --- |
| `fileio/rdt.go` (`RDTItemOffsets`, `ItemTextureData`, `ItemModelData`) | `fileio/room_items.rs` | `NumModels` records of (TIM offset, MD1 offset) at RDT offset index 10; MD1 offset 0 = no model; sections read to the end of the file |
| `geometry/md1geometry.go` `NewMD1Geometry` | `pld::textured_vertices`, `pld::parse_md1_geometry(…, None)` | Same page-band UVs as the player; component-local vertices without skeleton offsets |
| `render/item.go` `SetItemEntity`, `render/StaticEntity.go` | `ModelScene::upload_objects`, `ModelScene::render` | Object index = model index; 255 skipped; translate × rotateY(`Direction[1]` / 4096 × 360, or `MEMBER_SET` 15); drawn after the camera masks, before the player |
| `ui/inventorymanager.go` | `inventory.rs` | 11 slots; hand gun ×18 (size 1), knife, lighter in reserved slot 10 |
| `script/scriptaot.go` `ItemAotSet` (stored since Etapa 13) | `AotManager::item_at`, `Gameplay::pick_up_item` | Item area test with the door probes (centre and 300 units ahead) |

### Intentional differences from Go

- **Pickup exists.** Go stores item AOTs but never picks them up. Rust adds the item to the inventory (stacking an item already carried, else the first empty slot except the reserved one), records its `ItemPickedIndex` and removes the item and the object with its `md1_model_id`. The record persists across rooms with the script flags, so a taken item does not come back. The index is 16 bits and does not fit the script's (array, bit) flags, so it is kept in its own set instead of a CHECK bit array.
- **Full inventory** leaves the item in the room (logged).
- **Items before doors.** One action press takes an item in reach; only if there is none does it open a door.
- **Keys.** Go never checks door keys and the meaning of `KeyId`/`KeyType` is not established in the reference, so doors still open; the log says whether an item with that id is carried.
- **TIM palette bands.** Go's 4-bit path picks the palette with `x / (width / count)`, which indexes past the last palette when the width is not a multiple of the count (room object TIMs: 128 px, 3 palettes; Go would panic). Rust uses Go's 8-bit formula `x × count / width` for both depths; it is identical for evenly divisible widths, so PLD textures are unchanged.
- **Missing model index.** Go indexes `ItemModelData` without a bounds check; Rust logs the object and draws nothing.
- **One GL program per object mesh.** Each object mesh reuses the player's renderer and compiles its own program on first use (a few per room).

### Validation

| Check | Result |
| --- | --- |
| `cargo test` | Passed: 78 tests, including the object model table, inventory slots and stacking, item area probes and hiding picked items with their model |
| Real data (local `data/Pl0/Rdt`, temporary probe) | 125 rooms, 540 model records: 522 decode, 18 have no MD1; after the init script, all 78 placed objects resolve to a decoded model, and 19 of 23 items link to a placed object |
| Pickup (temporary probe, 120 script frames per room) | 75 rooms have an item: 71 are taken, hidden with their model in 60, and absent after reloading the room; the other 4 have a zero-size area (parked at 0,0 or 30000,30000 until an event) |
| Windows runtime | ROOM1000, 1010, 1020, 1180, 1190, 11A0, 11B0 load without errors; object meshes placed by the room scripts upload (2 in 1010, 2 in 1020, 1 in 11A0) |
| Pi Zero 2 W | Not run here |

## Etapa 16 — ESP sprites

| Go source | Rust | Behavior |
| --- | --- | --- |
| `fileio/esp.go` `LoadESPStream` | `fileio/esp.rs` `parse_esp` | 8 slot ids (0xFF = unused); block offset of slot `i` at `eof − i × 4`; 8-byte block header, 8-byte frames, 4-byte sprite-sheet cells, 8 u16 movement offsets |
| `fileio/rdt_esp.go` `LoadRDT_ESP` | `esp::parse_room_esp` | Section from RDT offset 18 to offset 19 + 4; one TIM per used slot, back to back from offset 20, advancing by `TIMOutput.NumBytes` (`TimImage::byte_len`) |
| `render/sprite.go` `BuildSpriteTexture` | `EspAnimation::drawable_frames`, `SpriteRenderer::new` | A frame is drawn when its side is not 0; its cell is `cells[sprite_id]`, a `side × side` square at `(image_x, image_y)`; the all-zero colour is transparent |
| `render/sprite.go` `AddSprite`, `geometry.NewBillboardSprite` | `SpriteRenderer::set_sprites` | 2048-unit camera-facing billboard at the `SCE_ESPR_ON` position |
| `render/sprite.go` `advanceSpriteFrame` | `sprite_renderer::advance_frame` | After more than 0.5 s, next frame, wrapping |
| `shader/openbiohazard2.*` `renderSprite`, `renderBackgroundTransparent` | sprite shader | Binary alpha; a transparent pixel writes no depth (Go: depth 1; Rust: `discard`) |

### Intentional differences from Go

- **Sprites are drawn.** Go builds the sprite entity but `RenderSprites` is commented out in `render/rendermain.go`, so Go shows no sprites.
- **Sheet chosen by id.** Go always draws sheet 0 (`// TODO: Calculate index based on id`). Rust draws the sheet whose ESP slot id equals the `SCE_ESPR_ON` id, and each sheet animates on its own.
- **Billboard centred on the position.** Go's `NewBillboardSprite` puts the sprite position at a corner and reads the camera axes from the first column of the view matrix, which mixes them. Rust centres the quad and uses the view matrix rows (camera right and up).
- **One texture per sheet.** Go uploads one texture per frame. Rust uploads the TIM sheet once and selects the frame with a UV rectangle; billboards share one static VBO, rebuilt only when the script changes the sprite list.
- **Frames that would read outside the TIM** are skipped instead of panicking.
- **Movement records** (8 u16 offsets after the cells) are bounds-checked only; Go reads the first record of each and never uses them.
- **Common effects are not drawn.** Go reads `Common/Data/CORE00.ESP` at start-up and discards it. Its slots are ids 0–7, which are exactly the ids of the 9 script sprites that do not resolve in their room's ESP; the TIM sheet for those common effects is not identified in Go, so they are logged and skipped.

### Validation

| Check | Result |
| --- | --- |
| `cargo test` | Passed: 84 tests, including a synthetic ESP section (used/unused slots, offsets counted from the end, frames, cells, truncation), drawable-frame filtering, `TimImage::byte_len`, frame UVs, Go's 0.5 s frame timing and the billboard axes |
| Real data scan (local `data/Pl0/Rdt`, 125 rooms) | 103 rooms have an ESP section, all parse with their TIMs (no errors). After the init script and 120 room-script frames, 28 `SCE_ESPR_ON` sprites: 19 resolve to a room sheet with drawable frames; the other 9 use ids 0, 3, 4 and 5, the `CORE00.ESP` slots |
| `CORE00.ESP` | Parses with Go's layout: 8 slots, ids 3, 5, 0, 1, 2, 6, 7, 4 |
| Windows runtime | ROOM1000 uploads 5 ESP sheets without shader errors; the room script places sprites 13 and 14 near (19005, 0, 1700) and (23473, 0, 2857) and core sprite 4, which is logged as not drawn |

## Etapa 17 — enemies

| Go source | Rust | Behavior |
| --- | --- | --- |
| `fileio/emd.go` (`LoadEMDStream`) | `fileio/emd.rs` (`parse_emd`, `load_emd`) | 8-byte header and an 8-offset directory (unknown, EDD/EMR ×3, MD1); EDD, EMR and MD1 parsed with the PLD readers; texture from the separate `EM0xx.TIM` |
| `script/script.go` `ScriptSceEmSet`, `resource/paths.go` `ENEMY_FILE` | `emd::emd_filename`, `app::load_enemy_model`, `app::find_emd_dir` | `EM%03X.EMD` in the `emd0` folder next to the RDT folder (`emd0`, `EMD0` or `Emd0`) |
| `render/enemyentity.go` (`SetEnemyData`, `GetModelMatrix`) | `ModelScene::update_enemies`, `ModelScene::render` | Position X/Y/Z, then rotation about Y from `DirY`; one draw per MD1 component with its bone matrix |
| `render/enemygroupentity.go` (`ClearEnemies`) | `enemy_models` / `enemy_instances` cleared in `change_room` | Enemy GPU data is released when the room changes |

### Intentional differences from Go

- **Enemies are drawn.** Go loads the EMD but `RenderEnemyEntity` only draws a debug marker. Rust draws the textured, lit and animated model with the camera masks.
- **Model file from `Id`, not `Type`.** Go names the file from the `Type` byte (offset 4). On the local data that names files that do not exist (ROOM1000: `Type` 0x40, 0x46, 0xC2, 0xC6), while the `Id` byte (offset 3) names an existing file for all 92 enemies the init scripts place (ROOM1000: six `EM01F`). Rust uses `Id` and does not skip enemies whose `Type` or `ModelType` is 0 (73 of the 92, so Go's filter would hide most of them).
- **Direction.** Go converts `DirY` with 65536 = 360°. Rust uses the 12-bit scale of the other script directions (4096 = 360°, as validated for `NextDir`); values past 4096 wrap.
- **Extra meshes.** Most enemy MD1 sections have more components than EMR bones (zombies: 17 meshes, 15 bones). Only components with a bone of the same index are drawn; Go's player renderer pairs them by index the same way.
- **Hierarchy check.** In 9 of the 58 EMD files the EMR mesh-id list runs one byte past the hierarchy region, which the PLD validation rejects. The EMD loader checks only the bone child lists.
- **Animation.** Go does not animate enemies. Rust loops the first animation set's EDD table (two or more frames) whose EMR root speed is smallest, so an enemy stands instead of walking in place. `Motion` and `Status` are not interpreted.
- **No collision or AI.** Like Go, enemies do not block the player, move or attack.

### Validation

| Check | Result |
| --- | --- |
| `cargo test` | Passed: 87 tests, including the EMD file name, the standing-pose choice and malformed EMD directories |
| Local `data/Pl0/emd0` | All 58 EMD files (with their TIM) decode: 3–27 bones, 132–5739 vertices |
| Local room scripts | The init scripts of 20 rooms place 92 enemies of 10 kinds; every kind has an `EM0xx.EMD` file |
| Windows runtime | ROOM1000 loads its 6 enemies with one shared `EM01F` model (15 bones, 1221 vertices, 512×256 TIM) without errors |

## Etapa 18 — menus and UI

| Go source | Rust | Behavior |
| --- | --- | --- |
| `state/gamestatemanager.go`, `state/*menustate.go`, `state/inputhandler.go` (`HandleInventoryToggle`) | `ui::GameState`, `ui::MenuFlow` | Main menu → Load Game (save screen), New Game (room), Special (Gallery does nothing, Exit → main menu), Option does nothing; Tab toggles the inventory; the inventory Exit tab returns to the room; entering a state resets its menu |
| `ui/menu.go` | `ui::menu::Menu` | Up/down clamped at both ends; action selects |
| `ui/inventorymenu.go` | `ui::menu::InventoryMenu` | Status fields, 2×4 grid, reserved slot above slot 1, top tabs File/Map/Item/Exit, cursor blink 50–120 in steps of 3 every 30 ms |
| `ui/inventorymanager.go` | `inventory::Inventory` (Etapa 15) | Slots drawn from the player's real inventory, including pickups |
| `ui/menuplayerhealth.go` | `ui::health` | Five ECG views, one column every 30 ms, wrap at 128, per-column fade; Go always shows "fine" |
| `ui_render/menumain.go`, `menusave.go`, `menuinventory.go` | `ui::screens` | Same source rectangles, positions and brightness factors |
| `resource/image16bit.go`, `render/screenimagemanager.go` | `ui::image::UiImage` | 320×240 composition; transparent source pixels skipped; brightness floored per channel; `convert16BitColor` |
| `resource/loader.go`, `fileio.LoadTIMImages` | `ui::image::load_tim_images`, `load_adt_image` | TIMs stored back to back until the end of the file |
| `client/inputhandler.go` | `app::read_menu_buttons` | Edge-triggered menu buttons (`IsActiveOnce`) |

### Commands

- `--game [DATA_DIR]` starts on the title menu, as Go's `main.go` does; New Game enters ROOM1000 at Go's debug start position.
- `--play` still starts directly in the room; Tab opens the inventory when the menu pictures are found next to the RDT (`data/Common/Data`).

### Intentional differences from Go

- **Pictures are loaded once** at start-up. Go reloads the menu files every time a state is entered.
- **The menu picture is uploaded only when it changes** (cursor move, ECG step, blink step), with `glTexSubImage2D` into one texture, instead of every frame.
- **Controller and extra keys.** Go only has Enter (action), arrows and Tab. Rust also accepts Space / Left Ctrl to confirm, Backspace or controller B to leave the inventory, controller A to confirm and Start to open the inventory (ignored while Select is held, so Start+Select still quits).
- **The room pauses** while a menu is open; leaving a menu does not also trigger the room action button in the same frame.
- **Case-insensitive file lookup.** Go uses `Common/DATP`; this install has `Common/Data`. Rust looks for `Data` or `DATP` and matches file names ignoring case.
- **Missing pictures disable the menus** with a warning instead of stopping the program.
- **Inventory icons** come from the real inventory (Etapa 15 pickups), not only Go's fixed starting items.
- Go draws the second pipe right of the portrait at `y = HEALTH_POS_X + 2`; kept as is.

### Validation

| Check | Result |
| --- | --- |
| `cargo test` | Passed: 104 tests, including menu routing, inventory grid navigation, cursor blink, ECG timing and colours, picture composition (transparency, brightness, clipping), back-to-back TIMs and case-insensitive lookup |
| Local `data/Common/Data` | `Tit_bg.adt` and `type00.adt` 320×240; `tmojipal.bin` 3 TIMs, `st0_pl.tim` 8 TIMs, `itemall.bin` 3 TIMs; main, special, save and inventory screens compose with every pixel covered |
| Windows runtime | `--game` and `--play` load the menu pictures and run without errors |

## Etapa 19 — remaining Go features

An audit of every non-test Go file outside `cmd/` found four run-time features still missing; Etapa 19 migrates them.

| Go source | Rust | Behavior |
| --- | --- | --- |
| `render/debugentity.go`, `geometry/debuggeometry.go`, `scageometry.go`, `circle.go`, `ellipse.go`, `quad.go` | `debug_geometry.rs`, `graphics/debug_renderer.rs` | Go's debug entities: collision shapes (red; rectangles, the three triangles, 8-segment circles and ellipses), ramps and stairs (magenta), the active camera's switch regions (green), doors (blue), item areas and AOT triggers (cyan), enemy boxes 1200×3200×1200 shifted down by half their height (yellow); Go's colours and alpha |
| `fileio/rdt_msg.go` | `fileio/msg.rs` | Offset table at RDT offset 13, Go's 6×16 character table, 0xF3 `?`, 0xFC line break, other codes ≥ 96 dropped; last message ends at 0xFE or after 200 bytes |
| `fileio/rdt_flr.go` | `fileio/flr.rs` | Count + 12-byte records at RDT offset 11 |
| `resource/validation.go`, `resource/paths.go` | `data_check.rs` | `--game` checks Go's core folders and critical files before opening a window |

Not migrated, because Go does not use them at run time: `fileio/do2.go` and `fileio/sap.go` (read only by the `cmd/` tools), `fileio/vab.go` / `rdt_vab.go` (Go parses the room sound bank only to validate it and plays no sound), `script/scriptdebug.go` and `scriptopcodedocs.go` (Go's script trace printer), `fileio/streamreader.go` (Rust reads from byte slices), and the `DEBUG_DUMP` JSON dump (disabled in Go by `enableDebugDump = false`).

### Intentional differences from Go

- **The overlay is optional.** Go always draws its debug entities over the game. Rust draws them only after F1, or from the start with `OBH2_DEBUG_OVERLAY=1` (the Console Zero has no F1 key). They are drawn last, blended, without depth test, so the masks never hide them.
- **The overlay follows the scripts.** Go builds it when a room loads and on camera changes. Rust rebuilds it every frame while it is on, so script changes (new doors, removed collision) show at once. The VBO only grows, so this costs no allocation once a room is drawn.
- **Messages and floor sounds are kept, not discarded.** Go decodes and throws them away. Rust reports their count at room load; the parsers return them for a future message box and audio stage. An unreadable section is logged instead of failing the room.
- **The data check lists every missing entry** instead of stopping at the first. Names match without regard to case, and `Data`/`DATP` and `Rdt`/`RDP` are both accepted (Go hard-codes `DATP` and `RDP`). Only `--game` checks; `--play` and the diagnostic modes open the given files directly with contextual errors.

### Validation

| Check | Result |
| --- | --- |
| `cargo test` | Passed: 113 tests, including every collision shape's vertex count, slopes, overlay colour order, enemy box extents, MSG decoding and offset table errors, FLR records, and the data check on synthetic trees |
| Real data scan (125 rooms) | Every MSG and FLR section reads: 1067 messages, 349 floor-sound areas; the collision overlay of all rooms is 8535 triangles |
| Windows runtime | `--play` ROOM1000 with `OBH2_DEBUG_OVERLAY=1` and `--game` run without shader or data errors; `--game` reports "Game data check passed"; a folder without game data is rejected with the full list of missing entries |

## Go parity status

Every non-test Go file outside `cmd/` is listed below. Each one is migrated, or not needed because Go itself does not use it at run time. The Rust engine therefore no longer needs the Go code as a reference for anything the Go engine does; further features (sound, message boxes, combat, enemy AI, cutscenes, saving) are not in Go and are new Rust work.

| Go file | Status | Rust |
| --- | --- | --- |
| `client/inputhandler.go` | Migrated | `app.rs` `read_input`, `read_menu_buttons` (SDL keyboard + game controller); Go's `DEBUG_DUMP` key is off in Go (`enableDebugDump = false`) and not migrated |
| `client/windowhandler.go` | Migrated | `app.rs` `run` (SDL2 window, GL context, frame timer) |
| `fileio/adt.go` | Migrated | `fileio/adt.rs` |
| `fileio/bin.go` | Migrated | `fileio/bin.rs` |
| `fileio/bitreader.go` | Migrated | `fileio/bitreader.rs` |
| `fileio/do2.go` | Not used by Go at run time | only `cmd/` tools read door models; no door animation in Go |
| `fileio/edd.go` | Migrated | `fileio/pld.rs` `parse_edd` |
| `fileio/emd.go` | Migrated | `fileio/emd.rs` (Etapa 17) |
| `fileio/emr.go` | Migrated | `fileio/pld.rs` `parse_emr_frames` |
| `fileio/esp.go` | Migrated | `fileio/esp.rs` (Etapa 16) |
| `fileio/md1.go` | Migrated | `fileio/pld.rs` MD1 geometry, normals |
| `fileio/pld.go` | Migrated | `fileio/pld.rs` |
| `fileio/rdt.go` | Migrated | `fileio/rdt.rs` plus the section readers below |
| `fileio/rdt_esp.go` | Migrated | `fileio/esp.rs` `parse_room_esp` |
| `fileio/rdt_flr.go` | Migrated | `fileio/flr.rs` (Etapa 19); Go reads and discards it |
| `fileio/rdt_lit.go` | Migrated | `fileio/lit.rs` (Etapa 14) |
| `fileio/rdt_msg.go` | Migrated | `fileio/msg.rs` (Etapa 19); Go decodes and discards it |
| `fileio/rdt_pri.go` | Migrated | `fileio/rdt.rs` `parse_pri_masks` |
| `fileio/rdt_rid.go` | Migrated | `fileio/rdt.rs` cameras |
| `fileio/rdt_rvd.go` | Migrated | `world.rs` `parse_rvd` |
| `fileio/rdt_sca.go` | Migrated | `world.rs` `parse_sca` |
| `fileio/rdt_scd.go` | Migrated | `fileio/scd.rs` (Etapas 12–13) |
| `fileio/rdt_vab.go` | Not needed | Go parses the room sound bank only to validate it and plays no sound; a Rust audio stage would need a full VAB/VAG decoder, not this check |
| `fileio/sap.go` | Not used by Go at run time | only `cmd/` tools convert SAP to WAV |
| `fileio/streamreader.go` | Not needed | Rust reads little-endian fields from byte slices with bounds checks |
| `fileio/tim.go` | Migrated | `fileio/tim.rs` |
| `fileio/vab.go` | Not needed | see `rdt_vab.go` |
| `game/debug.go` | Migrated | `main.rs` `go_diagnostic_player_transform` |
| `game/gamemain.go` | Migrated | `app.rs` camera and room switching |
| `game/player.go` | Migrated | `world.rs` `Player` |
| `game/roomscript.go` | Migrated | `fileio/scd.rs`, `fileio/rdt.rs` (room file name, roomcut index) |
| `geometry/circle.go` | Migrated | `debug_geometry.rs` (Etapa 19) |
| `geometry/coordinate_utils.go` | Not needed | Go maps 2D entity pixels to NDC and UV; Rust composes the 320×240 menu screen on the CPU (`ui/image.rs`) and fits it with `graphics/renderer.rs` |
| `geometry/debuggeometry.go` | Migrated | `debug_geometry.rs` (Etapa 19) |
| `geometry/ellipse.go` | Migrated | `debug_geometry.rs` (Etapa 19) |
| `geometry/md1geometry.go` | Migrated | `fileio/pld.rs` (UV page offset, normals) |
| `geometry/quad.go` | Migrated | `debug_geometry.rs`, `scd::quad_contains` |
| `geometry/scageometry.go` | Migrated | `debug_geometry.rs` `sloped_surface` |
| `geometry/triangle.go` | Migrated | `fileio/pld.rs` triangle expansion |
| `main.go` | Migrated | `main.rs` (`--game`, `--play`, data check) |
| `render/AnimatedEntity.go` | Migrated | `animation.rs`, `graphics/model_renderer.rs` |
| `render/StaticEntity.go` | Migrated | `graphics/model_renderer.rs` `from_mesh` (room objects) |
| `render/animation.go` | Migrated | `animation.rs` |
| `render/camera.go` | Migrated | `graphics/model_renderer.rs` camera matrices, `math.rs` |
| `render/cameramask.go` | Migrated | `graphics/mask_renderer.rs` |
| `render/constants.go` | Migrated | renderer constants in `graphics/` |
| `render/debugentity.go` | Migrated | `graphics/debug_renderer.rs` + `debug_geometry.rs` (Etapa 19, F1) |
| `render/enemyentity.go` | Migrated | `app.rs` enemy models (Etapa 17) |
| `render/enemygroupentity.go` | Migrated | `app.rs` enemy models (Etapa 17) |
| `render/enemyrenderer.go` | Migrated | `app.rs` enemy models (Etapa 17) |
| `render/entity2d.go` | Migrated | `ui/image.rs` screen composition + `graphics/renderer.rs` (Etapa 18) |
| `render/item.go` | Migrated | `fileio/room_items.rs`, `app.rs` (Etapa 15) |
| `render/opengl_renderer.go` | Migrated | `graphics/*_renderer.rs` |
| `render/rendermain.go` | Migrated | `app.rs` `ModelScene::render` |
| `render/room.go` | Migrated | `fileio/room_items.rs`, `fileio/esp.rs` |
| `render/scenesystem.go` | Migrated | `app.rs` `ModelScene` |
| `render/screenimagemanager.go` | Migrated | `ui/` (Etapa 18) |
| `render/sprite.go` | Migrated | `graphics/sprite_renderer.rs` (Etapa 16; Go leaves its call commented out) |
| `render/texture.go` | Migrated | `graphics/texture.rs` |
| `render/viewsystem.go` | Migrated | `graphics/model_renderer.rs` projection |
| `resource/image16bit.go` | Migrated | `fileio/adt.rs`, `ui/image.rs` |
| `resource/loader.go` | Migrated | `ui/image.rs` |
| `resource/paths.go` | Migrated | `data_check.rs`, `ui/mod.rs` (case-insensitive, `Data`/`DATP`, `Rdt`/`RDP`) |
| `resource/validation.go` | Migrated | `data_check.rs` (Etapa 19, `--game`) |
| `script/script.go` | Migrated | `script/mod.rs` (Etapa 13) |
| `script/scriptanimation.go` | Migrated | `script/mod.rs` |
| `script/scriptaot.go` | Migrated | `script/aot.rs` |
| `script/scriptcalculator.go` | Migrated | `script/mod.rs` |
| `script/scriptcontrolflow.go` | Migrated | `script/mod.rs` |
| `script/scriptdebug.go` | Not needed | Go's script trace printing; Rust logs script errors per thread |
| `script/scriptevent.go` | Migrated | `script/mod.rs` |
| `script/scriptopcodedocs.go` | Not needed | opcode names for Go's debug printer |
| `script/scriptsprite.go` | Migrated | `script/aot.rs` sprites |
| `script/scriptthread.go` | Migrated | `script/mod.rs` |
| `shader/shader.go` | Migrated | GLSL ES 1.00 shaders in each `graphics/*_renderer.rs` |
| `shader/shadersystem.go` | Migrated | uniform locations in each `graphics/*_renderer.rs` |
| `state/gamestate.go` | Migrated | `app.rs` main loop (room load, scripts, events, debug entities) |
| `state/gamestatemanager.go` | Migrated | `ui/` `MenuFlow` (Etapa 18) |
| `state/inputhandler.go` | Migrated | `app.rs` input |
| `state/inventorymenustate.go` | Migrated | `ui/` (Etapa 18) |
| `state/loadsavemenustate.go` | Migrated | `ui/` (Etapa 18; Go saves nothing either) |
| `state/mainmenustate.go` | Migrated | `ui/` (Etapa 18) |
| `state/specialmenustate.go` | Migrated | `ui/` (Etapa 18) |
| `ui/inventorymanager.go` | Migrated | `inventory.rs` (Etapa 15) |
| `ui/inventorymenu.go` | Migrated | `ui/menu.rs` |
| `ui/menu.go` | Migrated | `ui/menu.rs` |
| `ui/menuplayerhealth.go` | Migrated | `ui/health.rs` |
| `ui_render/menuinventory.go` | Migrated | `ui/screens.rs` |
| `ui_render/menumain.go` | Migrated | `ui/screens.rs` |
| `ui_render/menusave.go` | Migrated | `ui/screens.rs` |
| `world/aot.go` | Migrated | `script/aot.rs` |
| `world/cameraswitch.go` | Migrated | `world.rs` `CameraSwitches` |
| `world/collision.go` | Migrated | `world.rs` |
| `world/gameworld.go` | Migrated | `app.rs` `Gameplay` |
