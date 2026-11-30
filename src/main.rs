mod animation;
mod app;
mod data_check;
mod debug_geometry;
mod fileio;
mod graphics;
mod inventory;
mod math;
mod script;
mod ui;
mod world;

use std::{env, ffi::OsString, path::PathBuf, process};

fn main() {
    if let Err(error) = run() {
        eprintln!("OpenBiohazard2-Rust: {error}");
        process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let args: Vec<OsString> = env::args_os().skip(1).collect();
    let command = args.first().and_then(|value| value.to_str()).unwrap_or("");

    match command {
        "" | "--png" => {
            let path = match args.len() {
                0 => PathBuf::from("assets/test_texture.png"),
                1 if command == "--png" => PathBuf::from("assets/test_texture.png"),
                2 if command == "--png" => PathBuf::from(&args[1]),
                _ => return Err(usage_error()),
            };
            app::run(app::TextureSource::Png(path)).map_err(|error| error.to_string())
        }
        "--adt" if args.len() == 2 => {
            let path = PathBuf::from(&args[1]);
            let image = fileio::adt::load_adt_file(&path)?;
            let description = path.display().to_string();
            report_image(&description, &image);
            app::run(app::TextureSource::Rgba {
                width: image.width(),
                height: image.height(),
                pixels: image.to_rgba(),
                description,
            })
            .map_err(|error| error.to_string())
        }
        "--bin" if args.len() == 3 => {
            let path = PathBuf::from(&args[1]);
            let index = parse_index(&args[2])?;
            let mut archive = fileio::bin::BinArchive::open(&path)?;
            let entry = archive.entry(index)?;
            let image = archive.decode_adt_entry(index)?;
            let description = format!(
                "{} entry {index}/{} (offset {}, {} compressed bytes)",
                path.display(),
                archive.entry_count(),
                entry.offset,
                entry.length
            );
            report_image(&description, &image);
            app::run(app::TextureSource::Rgba {
                width: image.width(),
                height: image.height(),
                pixels: image.to_rgba(),
                description,
            })
            .map_err(|error| error.to_string())
        }
        "--rdt" if (2..=4).contains(&args.len()) => {
            let rdt_path = PathBuf::from(&args[1]);
            let rdt = fileio::rdt::RdtFile::open(&rdt_path)?;
            print_rdt(&rdt);
            if args.len() == 2 {
                return Ok(());
            }

            let camera_index = parse_index(&args[2])?;
            let bin_path = args
                .get(3)
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("data/Common/bin/roomcut.bin"));
            let mut session = fileio::rdt::RdtCameraSession::open(rdt, &bin_path, camera_index)?;
            let initial = session.load_camera(camera_index)?;
            app::report_camera(&session, &initial)?;
            report_image(&rdt_path.display().to_string(), &initial.image);
            app::run(app::TextureSource::RdtCamera(Box::new(
                app::RdtCameraSource {
                    session,
                    initial,
                    model: None,
                    gameplay: None,
                },
            )))
            .map_err(|error| error.to_string())
        }
        "--rdt-model" | "--play" if (4..=5).contains(&args.len()) => {
            let rdt_path = PathBuf::from(&args[1]);
            let camera_index = parse_index(&args[2])?;
            let pld_path = PathBuf::from(&args[3]);
            let bin_path = args
                .get(4)
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("data/Common/bin/roomcut.bin"));
            // data/Pl0/Rdt/ROOM….RDT → data/Common/Data (menu pictures).
            let common_data = rdt_path.ancestors().nth(3).and_then(ui::common_data_dir);
            play(
                &rdt_path,
                camera_index,
                &pld_path,
                &bin_path,
                app::UiConfig {
                    common_data,
                    start_in_menu: false,
                },
            )
        }
        "--game" if args.len() <= 2 => {
            // Title menu first (Go main.go); "New Game" starts ROOM1000 at
            // Go's debug start position.
            let data = args
                .get(1)
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("data"));
            // Go `resource.ValidateFilesExist`: stop before opening a window.
            data_check::validate(&data)?;
            let common_data = ui::common_data_dir(&data);
            play(
                &data.join("Pl0").join("Rdt").join("ROOM1000.RDT"),
                0,
                &data.join("Pl0").join("PLD").join("PL00.PLD"),
                &data.join("Common").join("bin").join("roomcut.bin"),
                app::UiConfig {
                    common_data,
                    start_in_menu: true,
                },
            )
        }
        "--inspect-pld" if args.len() == 2 => {
            let path = PathBuf::from(&args[1]);
            let model = fileio::pld::load_static_pld(&path)?;
            report_model(&path, &model);
            report_animation(&fileio::pld::load_pld(&path)?);
            Ok(())
        }
        "--decode-rdt" if (4..=5).contains(&args.len()) => {
            let rdt_path = PathBuf::from(&args[1]);
            let camera_index = parse_index(&args[2])?;
            let output = PathBuf::from(&args[3]);
            let bin_path = args
                .get(4)
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("data/Common/bin/roomcut.bin"));
            let rdt = fileio::rdt::RdtFile::open(&rdt_path)?;
            let mut session = fileio::rdt::RdtCameraSession::open(rdt, &bin_path, camera_index)?;
            let selection = session.load_camera(camera_index)?;
            app::report_camera(&session, &selection)?;
            selection.image.write_png(&output)?;
            report_image(&bin_path.display().to_string(), &selection.image);
            println!("Diagnostic PNG written to {}", output.display());
            Ok(())
        }
        "--decode-adt" if args.len() == 3 => {
            let input = PathBuf::from(&args[1]);
            let output = PathBuf::from(&args[2]);
            let image = fileio::adt::load_adt_file(&input)?;
            image.write_png(&output)?;
            report_image(&input.display().to_string(), &image);
            println!("Diagnostic PNG written to {}", output.display());
            Ok(())
        }
        "--decode-bin" if args.len() == 4 => {
            let input = PathBuf::from(&args[1]);
            let index = parse_index(&args[2])?;
            let output = PathBuf::from(&args[3]);
            let mut archive = fileio::bin::BinArchive::open(&input)?;
            let entry = archive.entry(index)?;
            let image = archive.decode_adt_entry(index)?;
            image.write_png(&output)?;
            println!(
                "Decoded {} entry {index}/{}: offset {}, {} compressed bytes",
                archive.path().display(),
                archive.entry_count(),
                entry.offset,
                entry.length
            );
            report_image(&input.display().to_string(), &image);
            println!("Diagnostic PNG written to {}", output.display());
            Ok(())
        }
        "--help" | "-h" => {
            print_usage();
            Ok(())
        }
        _ => Err(usage_error()),
    }
}

/// Loads a room, its camera and the player model, then runs the game loop.
fn play(
    rdt_path: &std::path::Path,
    camera_index: usize,
    pld_path: &std::path::Path,
    bin_path: &std::path::Path,
    ui_config: app::UiConfig,
) -> Result<(), String> {
    let rdt = fileio::rdt::RdtFile::open(rdt_path)?;
    let (position, yaw_degrees) = go_diagnostic_player_transform(&rdt)?;
    let static_model = fileio::pld::load_static_pld(pld_path)?;
    report_model(pld_path, &static_model);
    let model = fileio::pld::load_pld(pld_path)?;
    report_animation(&model);
    println!(
        "PLD placement: Go debug start position {position:?}, yaw={yaw_degrees}° (not a gameplay spawn)"
    );
    print_rdt(&rdt);
    let gameplay = app::Gameplay::load(&rdt, position, yaw_degrees);
    let mut session = fileio::rdt::RdtCameraSession::open(rdt, bin_path, camera_index)?;
    let initial = session.load_camera(camera_index)?;
    app::report_camera(&session, &initial)?;
    report_image(&bin_path.display().to_string(), &initial.image);
    app::run_with_ui(
        app::TextureSource::RdtCamera(Box::new(app::RdtCameraSource {
            session,
            initial,
            model: Some(app::ModelOverlay {
                model,
                placement: graphics::model_renderer::Placement {
                    position,
                    yaw_degrees,
                },
            }),
            gameplay: Some(gameplay),
        })),
        Some(ui_config),
    )
    .map_err(|error| error.to_string())
}

fn parse_index(value: &OsString) -> Result<usize, String> {
    value
        .to_str()
        .ok_or_else(|| "index is not valid UTF-8".to_owned())?
        .parse::<usize>()
        .map_err(|error| format!("invalid index {:?}: {error}", value))
}

fn report_image(source: &str, image: &fileio::adt::AdtImage) {
    println!(
        "Decoded ADT from {source}: {}×{} pixels, {} decompressed bytes, {} image words",
        image.width(),
        image.height(),
        image.raw_data().len(),
        image.pixels().len()
    );
}

fn report_model(path: &std::path::Path, model: &fileio::pld::StaticPldModel) {
    println!(
        "Static PLD {}: {} components, {} stored vertices, {} triangles + {} quads = {} triangles, {} expanded draw vertices; neutral-pose bounds min={:?} max={:?}",
        path.display(),
        model.component_count,
        model.stored_vertex_count,
        model.triangle_count,
        model.quad_count,
        model.triangulated_face_count(),
        model.draw_vertex_count(),
        model.bounds.min,
        model.bounds.max
    );
}

fn report_animation(model: &fileio::pld::PldModel) {
    let tim = &model.texture;
    println!(
        "PLD texture: {}×{} TIM, {} palettes; {} animation tables ({}), {} EMR frames, {} GPU vertices in {} components",
        tim.width(),
        tim.height(),
        tim.palette_count(),
        model.animations.len(),
        model
            .animations
            .iter()
            .map(|table| table.len().to_string())
            .collect::<Vec<_>>()
            .join("/"),
        model.frames.len(),
        model.vertices.len(),
        model.components.len()
    );
}

fn go_diagnostic_player_transform(rdt: &fileio::rdt::RdtFile) -> Result<([f32; 3], f32), String> {
    let identity = rdt.identity.ok_or_else(|| {
        format!(
            "no model diagnostic placement is defined for RDT filename {}",
            rdt.path().display()
        )
    })?;
    // Migrated from Go game/debug.go `DebugLocations` (stage 1 only) and the
    // 180° start rotation in main.go. These are the source engine's debug
    // start points, not script-driven gameplay spawns.
    let position = match (identity.stage, identity.room) {
        (1, 0x00) => [18_800.0, 0.0, -3_160.0],
        (1, 0x01) => [-15_047.0, 0.0, -11_799.0],
        (1, 0x02) => [-25_059.0, 0.0, 20_944.0],
        (1, 0x18) => [-9_212.0, 0.0, 2_520.0],
        (1, 0x19) => [-6_168.0, 0.0, -15_445.0],
        (1, 0x1a) => [-7_250.0, 0.0, -550.0],
        (1, 0x1b) => [-8_353.0, 0.0, -20_638.0],
        _ => {
            return Err(format!(
                "no Go debug start position for stage {}, room 0x{:02x}; available: ROOM1000, 1010, 1020, 1180, 1190, 11A0, 11B0",
                identity.stage, identity.room
            ))
        }
    };
    Ok((position, 180.0))
}

fn print_rdt(rdt: &fileio::rdt::RdtFile) {
    let header = rdt.header;
    println!(
        "RDT {}: sprites={}, cameras={}, models={}, items={}, doors={}, rooms={}, reverb={}, sprite_max={}",
        rdt.path().display(),
        header.num_sprites,
        header.num_cameras,
        header.num_models,
        header.num_items,
        header.num_doors,
        header.num_rooms,
        header.num_reverb,
        header.sprite_max
    );
    if let Some(identity) = rdt.identity {
        println!(
            "Room identity from filename: stage={}, room=0x{:02x}, player={}",
            identity.stage, identity.room, identity.player
        );
    } else {
        println!(
            "Room identity unavailable: filename does not match Go's ROOM%01d%02x%01d.RDT format"
        );
    }

    for (index, camera) in rdt.cameras.iter().enumerate() {
        let image_index = rdt
            .identity
            .and_then(|identity| identity.background_image_index(index).ok());
        let image_mapping = image_index.map_or_else(
            || "roomcut entry=unavailable".to_owned(),
            |slot| format!("roomcut entry={slot}"),
        );
        let mask_description = match (camera.mask_offset, camera.mask_count) {
            (Some(offset), Some(count)) => format!("{count} (PRI @ {offset})"),
            _ => "none".to_owned(),
        };
        println!(
            "camera {index}: flag=0x{:04x}, distance={}, from={:?}, to={:?}, FOV={:.6}°, masks={mask_description}, {image_mapping}",
            camera.flag,
            camera.distance_to_screen,
            camera.from,
            camera.to,
            camera.fov_degrees
        );
    }
}

fn usage_error() -> String {
    "invalid arguments; run with --help for usage".to_owned()
}

fn print_usage() {
    println!(
        "OpenBiohazard2-Rust\n\
         Usage:\n\
         cargo run --release -- [--png [PNG]]\n\
         cargo run --release -- --adt INPUT.ADT\n\
         cargo run --release -- --bin INPUT.BIN ENTRY_INDEX\n\
         cargo run --release -- --rdt INPUT.RDT [CAMERA_INDEX [ROOMCUT.BIN]]\n\
         cargo run --release -- --play INPUT.RDT CAMERA_INDEX MODEL.PLD [ROOMCUT.BIN]\n\
         cargo run --release -- --game [DATA_DIR]\n\
         cargo run --release -- --inspect-pld MODEL.PLD\n\
         cargo run --release -- --decode-rdt INPUT.RDT CAMERA_INDEX OUTPUT.PNG [ROOMCUT.BIN]\n\
         cargo run --release -- --decode-adt INPUT.ADT OUTPUT.PNG\n\
         cargo run --release -- --decode-bin INPUT.BIN ENTRY_INDEX OUTPUT.PNG\n\n\
         With no arguments, the SDL2 window uses assets/test_texture.png.\n\
         --rdt without a camera lists metadata; with a camera it renders the Go-mapped roomcut image.\n\
         --play (alias --rdt-model) walks the textured, animated PLD model through the room:\n\
         arrows/D-pad move, Space/A acts, Tab/Start opens the inventory, Page Up/Down switch\n\
         cameras, Esc or Start+Select (1 s) quits.\n\
         --game opens the title menu (DATA_DIR defaults to data); New Game starts ROOM1000.\n\
         Diagnostic PNG output can be placed under target/diagnostics/ to keep it ignored by Git."
    );
}
