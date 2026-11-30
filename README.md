# OpenBiohazard2-Rust

Rust engine for the original Resident Evil 2 PC data, built for the Raspberry Pi Zero 2 W (SDL2, OpenGL ES 2.0) and testable on Windows. It started as a migration of [OpenBiohazard2](https://github.com/samuelyuan/OpenBiohazard2) (Go); since Etapa 19 everything the Go engine does at run time has a Rust equivalent, so the Go code is no longer needed as a reference (see "Go parity status" in [docs/MIGRATION.md](docs/MIGRATION.md)). The game files are never part of this repository: the program reads the user's own copy from `data/`.

The 640×480 SDL2 window uses GLSL ES 1.00, a VBO rectangle made of two triangles, and a direct RGBA texture upload. The image is decoded once at startup, fitted to the drawable framebuffer without changing its aspect ratio, and released with the renderer. The blue clear color and Escape/close controls remain available. With no arguments the application still shows `assets/test_texture.png`.

## Build and run on Windows (desktop testing)

Windows uses the prebuilt SDL2 Visual C++ libraries and a desktop OpenGL 2.1 context (the renderers only use the GL 2.0 subset shared with GLES 2.0, so the Pi path is unchanged). Requirements: Rust with the `x86_64-pc-windows-msvc` toolchain and the Visual Studio Build Tools (C++ workload). CMake is not needed.

In PowerShell, from the project root:

```powershell
# Downloads SDL2 into windows\SDL2 (ignored by Git); set SDL2_DIR to use another copy
powershell -ExecutionPolicy Bypass -File scripts\setup-windows.ps1

cargo build --release
cargo test

# Test texture, then a playable room (game files in data\, same layout as on the Pi)
.\target\release\openbiohazard2-rust.exe
.\target\release\openbiohazard2-rust.exe --play data/Pl0/Rdt/ROOM1000.RDT 0 data/Pl0/PLD/PL00.PLD
```

`build.rs` adds the SDL2 library folder to the linker path and copies `SDL2.dll` next to the executables in `target\debug` and `target\release`. `SDL_VIDEODRIVER=kmsdrm` is only for the Pi; do not set it on Windows. To test the GLES 2.0 context on Windows (needs a driver with `WGL_EXT_create_context_es2_profile`, or ANGLE), set `OBH2_FORCE_GLES=1`.

## Build and run on Raspberry Pi Zero 2 W

Install SDL2 development files and build on the Pi so Cargo uses the Pi OS ABI. Run commands from the Rust project root. Keep the proprietary game files in the ignored local `data/` directory using their original capitalization and layout.

```bash
sudo apt update
sudo apt install build-essential pkg-config libsdl2-dev libdrm-dev libgbm-dev

cd ~/OpenBiohazard2-Rust
CARGO_BUILD_JOBS=1 cargo fmt --check
CARGO_BUILD_JOBS=1 cargo check
CARGO_BUILD_JOBS=1 cargo clippy -- -D warnings
CARGO_BUILD_JOBS=1 cargo test
CARGO_BUILD_JOBS=1 cargo build --release
```

Run an ADT stored in the room background archive, or an independent ADT:

```bash
SDL_VIDEODRIVER=kmsdrm ./target/release/openbiohazard2-rust --bin data/Common/bin/roomcut.bin 0
SDL_VIDEODRIVER=kmsdrm ./target/release/openbiohazard2-rust --adt data/Common/Data/Title_bg.adt
```

List the cameras in an RDT, including the corresponding `roomcut.bin` entry derived from the Go room/camera formula:

```bash
./target/release/openbiohazard2-rust --rdt data/Pl0/Rdt/ROOM1000.RDT
```

Render camera 0 from that RDT. The command derives entry 0 from `ROOM1000.RDT`; the optional final argument overrides the default BIN path:

```bash
SDL_VIDEODRIVER=kmsdrm ./target/release/openbiohazard2-rust --rdt data/Pl0/Rdt/ROOM1000.RDT 0
SDL_VIDEODRIVER=kmsdrm ./target/release/openbiohazard2-rust --rdt data/Pl0/Rdt/ROOM1000.RDT 0 data/Common/bin/roomcut.bin
```

While this window is open, press **Left** or **Right** to move to the previous or next camera. Navigation wraps across the cameras that have an unambiguous Go `roomcut.bin` slot. The selected background is decoded and uploaded only after a key press; the program keeps one room image/texture at a time. If reading or uploading a camera fails, it logs the error and leaves the current image visible. Press **Esc** to exit.

## Inspect a PLD model

Inspect the verified player model before opening a graphics context:

```bash
./target/release/openbiohazard2-rust --inspect-pld data/Pl0/PLD/PL00.PLD
```

## Play a room

Walk the player model through a room with textures, animation, camera masks, collision and automatic camera switching:

```bash
SDL_VIDEODRIVER=kmsdrm ./target/release/openbiohazard2-rust --play data/Pl0/Rdt/ROOM1000.RDT 0 data/Pl0/PLD/PL00.PLD
```

`--rdt-model` is kept as an alias of `--play`.

To start on the title menu instead, as Go does, use `--game` (the data folder defaults to `data`). **New Game** starts ROOM1000 at Go's debug start position:

```bash
SDL_VIDEODRIVER=kmsdrm ./target/release/openbiohazard2-rust --game
SDL_VIDEODRIVER=kmsdrm ./target/release/openbiohazard2-rust --game /path/to/data
```

The menus read `Tit_bg.adt`, `tmojipal.bin`, `type00.adt`, `st0_pl.tim` and `itemall.bin` from `data/Common/Data` (or `DATP`, any capitalization). Without them the game still runs, only the menus are disabled.

| Input | Keyboard | Controller |
| --- | --- | --- |
| Walk forward / backward | Up / Down | D-pad or left stick |
| Turn | Left / Right | D-pad or left stick |
| Pick up an item / open a door (stand in its area or face it) | Space or Left Ctrl | A |
| Open / close the inventory | Tab | Start |
| Menu: move / confirm / leave the inventory | Arrows / Enter, Space or Left Ctrl / Tab or Backspace | D-pad / A / Start or B |
| Previous / next camera (debug) | Page Up / Page Down | — |
| Debug overlay on/off (Go's debug entities) | F1 | — (set `OBH2_DEBUG_OVERLAY=1`) |
| Quit | Esc, or Enter+Backspace held 1 s | Start+Select (Back) held 1 s |

What runs in this mode:

- **Model:** PLD mesh with its TIM texture (4/8-bit palettes, Go's per-page UV offset), drawn per MD1 component with that component's bone matrix.
- **Animation:** EDD tables and EMR frames (12-bit angles), 30 ms per frame. Idle uses the neutral skeleton (Go pose −1), walking uses pose 0 and walking backward pose 1, as in Go `game/player.go`.
- **Camera masks:** PRI tiles from the RDT and the mask TIM stored after the background in `roomcut.bin` are drawn into the depth buffer at Go's `depth × 32` distance, so the player walks behind scenery.
- **Collision:** SCA rectangles, triangles, circles and ellipses per floor, plus ramps/stairs height and box climbing (Go `world/collision.go`).
- **Camera switching:** RVD regions switch to the region's `cam1` when the player enters them (Go `world/cameraswitch.go`).
- **Room scripts:** the SCD script VM runs the init script when a room loads and the room script at 30 script frames per second (conditions, flags, variables, loops, switch, sub-functions, event threads). Flags and variables persist across rooms. Scripts place doors, items, triggers, sprites, enemies and objects, change the camera, move the player and remove collision shapes. Event triggers start when the player enters them.
- **Lighting:** each camera's RDT LIT record lights the model per vertex: ambient colour plus three point lights (Lambert, linear falloff), with PlayStation modulation where 128 leaves the texture unchanged. The light changes with every camera switch.
- **Room objects and items:** object models from the RDT (offset 10) are drawn where `OBJ_MODEL_SET` places them, lit like the player. The action button takes an item in reach into the inventory (Go's starting hand gun, knife and lighter, 11 slots); the item and its model then stay gone, also after leaving and re-entering the room. The console prints the inventory.
- **Sprites:** effect sprites (fire, smoke, sparks) from the room's ESP sheets (RDT offsets 18–20) are drawn where `SCE_ESPR_ON` places them, as 2048-unit billboards facing the camera, one frame every 0.5 s as in Go. Transparent pixels write no depth, so camera masks hide sprites behind scenery. Common effects from `CORE00.ESP` (ids 0–7) are not drawn yet.
- **Enemies:** every enemy placed by `SCE_EM_SET` is drawn from its `emd0/EM0xx.EMD` model and `EM0xx.TIM` texture, lit like the player, standing in place in the animation whose frames move the root least. Each enemy kind is loaded once per room and shared by every enemy of that kind. Enemies do not move, attack or block the player (Go has no enemy AI or collision either).
- **Menus:** title menu (Load Game shows the save screen, New Game, Special with Gallery/Exit, Option does nothing, as in Go) and the inventory screen: player portrait, animated ECG ("fine"), File/Map/Item/Exit tabs and the item grid with Go's blinking cursor. The room is paused while a menu is open.
- **Doors:** set by the room scripts. Standing in a door's area (or facing it from up to 300 units) and pressing the action button loads the destination room and camera and places the player at the door's exit position, facing away from it.
- **Debug overlay:** F1 (or `OBH2_DEBUG_OVERLAY=1` at start) draws Go's debug entities over the room: collision shapes (red), ramps and stairs (magenta), camera switches of the active camera (green), doors (blue), item areas and AOT triggers (cyan) and enemy boxes (yellow).
- **Room data reported at load:** the number of room messages (MSG, decoded with Go's character table) and floor-sound areas (FLR). Go reads both and discards them; nothing shows them yet.
- **Start position:** Go's debug locations (`game/debug.go`) for ROOM1000, 1010, 1020, 1180, 1190, 11A0 and 11B0 with Go's 180° start rotation. Other rooms cannot be the starting room, but every room is reachable through doors.

Not in the Go engine either, so not migrated (future work done directly in Rust): sound and music (Go only parses the room VAB and FLR data), message boxes, item names and descriptions, the File and Map screens, real saving and loading, the gallery and options, enemy AI, combat and enemy collision, common `CORE00.ESP` sprites, locked doors and keys, door-opening animations (DO2, only read by Go's command-line tools) and script cutscene commands (player motion, camera moves, sound).

### Console Zero cartridge

`console-zero/` contains a native cartridge for the Console Zero launcher: copy `info.lua`, `jogo`, the aarch64 release binary and your own `data/` folder into one folder on the JOGOS partition. The Console Zero image needs SDL2 with KMSDRM and OpenGL ES (`BR2_PACKAGE_SDL2=y`, `BR2_PACKAGE_SDL2_KMSDRM=y`, `BR2_PACKAGE_SDL2_OPENGLES=y`). Start+Select held for one second returns to the launcher.

The RDT reader parses the core header, RID cameras, PRI mask tiles, SCA collision and RVD camera switches. To validate/export a selected camera without opening SDL/OpenGL:

```bash
mkdir -p target/diagnostics
./target/release/openbiohazard2-rust --decode-rdt data/Pl0/Rdt/ROOM1000.RDT 0 target/diagnostics/ROOM1000-camera0.png
```

Entry `0` in `roomcut.bin` maps to stage 1, room 0, camera 0 using the Go formula `((stage - 1) * 512) + (room * 16) + camera`. The Rust BIN reader keeps empty table slots so requested indices continue to refer to the original table positions.

SDL prints its active video driver and `GL_VENDOR`, `GL_RENDERER`, `GL_VERSION`, and `GL_SHADING_LANGUAGE_VERSION`. The hardware/software label is a heuristic based on `GL_RENDERER`; check the printed driver string if it reports “undetermined”. Press `Esc` or close the window to exit.

## Decode an ADT to a diagnostic PNG

The diagnostic path decodes without opening a graphics context and writes under ignored `target/diagnostics/` by default in the examples below:

```bash
cargo run --release -- --decode-bin data/Common/bin/roomcut.bin 0 target/diagnostics/room0.png
cargo run --release -- --decode-adt data/Common/Data/Title_bg.adt target/diagnostics/title_bg.png
file target/diagnostics/room0.png target/diagnostics/title_bg.png
```

Both tested resources decode to a 320×240 RGBA image. The diagnostic PNG intentionally matches Go's `ADTOutput.ConvertToPNG`; that Go helper clamps 5-bit channels above 15 because it parses them as signed 5-bit integers. The live texture follows Go's runtime `resource/image16bit.go` conversion instead, preserving the full 0–31 channel range and making an all-zero word transparent.

For another explicit source, use `--adt INPUT.ADT`, `--bin INPUT.BIN ENTRY_INDEX`, `--decode-adt INPUT.ADT OUTPUT.PNG`, or `--decode-bin INPUT.BIN ENTRY_INDEX OUTPUT.PNG`. `--png [PATH]` selects the PNG test texture. `--help` lists all forms. Relative paths are resolved from the current project directory; missing or invalid files return contextual errors.

## Local data and scope

The verified local layout includes `data/Common/bin/roomcut.bin` and standalone images under `data/Common/Data/`. The names are case-sensitive: the inspected install has `Data` and `Rdt`; do not rename them to `DATP` or `RDP`. `data/` and `target/` are ignored by Git. No game files or extracted PNGs are part of the repository.

ADT backgrounds, the minimal RDT/RID camera metadata needed to identify room backgrounds, the confirmed RDT-to-BIN index mapping, and untextured static PLD geometry are in scope. TIM mask composition, PLD textures and animation, other RDT sections, room scripts, collision, and gameplay are not implemented. See [docs/MIGRATION.md](docs/MIGRATION.md) for the Go/Rust mapping, camera/model data, validation results, and known limitations.
