use std::{
    collections::HashMap,
    error::Error,
    ffi::CStr,
    io,
    path::{Path, PathBuf},
    rc::Rc,
};

use sdl2::{
    controller::{Axis, Button, GameController},
    event::{Event, WindowEvent},
    keyboard::{Keycode, Scancode},
    video::{GLProfile, SwapInterval},
};

use crate::animation::{bone_transforms, Animation};
use crate::debug_geometry::{DebugMesh, DebugScene};
use crate::fileio::emd::{emd_filename, load_emd, standing_pose};
use crate::fileio::esp::{parse_room_esp, EspAnimation};
use crate::fileio::rdt::{RdtCamera, RdtCameraImage, RdtCameraSession, RdtFile};
use crate::fileio::room_items::{parse_room_object_models, RoomObjectModel};
use crate::fileio::scd::{load_scripts, Door, ItemAot, Script, AOT_EVENT};
use crate::fileio::{adt::AdtImage, pld::PldModel};
use crate::graphics::debug_renderer::DebugRenderer;
use crate::graphics::mask_renderer::MaskRenderer;
use crate::graphics::model_renderer::{ModelLight, ModelRenderer, Placement};
use crate::graphics::renderer::Renderer;
use crate::graphics::sprite_renderer::SpriteRenderer;
use crate::inventory::Inventory;
use crate::math::Mat4;
use crate::script::{
    aot::{AotManager, NO_MODEL},
    ScriptHost, ScriptVm,
};
use crate::ui::menu::MenuInput;
use crate::ui::{GameState, MenuFlow, MenuResources};
use crate::world::{
    parse_rvd, parse_sca, script_direction_degrees, CameraSwitches, CollisionEntity, Player,
    PlayerInput,
};

const WINDOW_WIDTH: u32 = 640;
const WINDOW_HEIGHT: u32 = 480;
/// Distance in front of the player probed for door areas. Measured on the
/// local stage data: doors reachable from free floor rise from 181/245 with
/// the centre only to 211/245 at 300 units, with little gain beyond.
const DOOR_REACH: f32 = 300.0;

type AppResult<T> = Result<T, Box<dyn Error>>;

pub enum TextureSource {
    Png(PathBuf),
    Rgba {
        width: u32,
        height: u32,
        pixels: Vec<u8>,
        description: String,
    },
    RdtCamera(Box<RdtCameraSource>),
}

pub struct ModelOverlay {
    pub model: PldModel,
    pub placement: Placement,
}

/// Room gameplay: player, SCA collision, RVD camera switches and the room
/// scripts with the objects they place (doors, items, triggers, ...).
pub struct Gameplay {
    pub player: Player,
    pub collision: Vec<CollisionEntity>,
    pub switches: CameraSwitches,
    pub aot: AotManager,
    init_script: Rc<Script>,
    room_script: Rc<Script>,
    camera_count: usize,
    /// Camera asked for by the script (`CUT_CHG`), applied by the event loop.
    camera_request: Option<usize>,
    /// Event trigger slot the player stood in on the previous frame.
    last_event: Option<u8>,
    player_number: u8,
    /// Room object models (RDT offset 10), indexed by `OBJ_MODEL_SET`'s
    /// object index as in Go's `ItemModelData`.
    object_models: Vec<Option<RoomObjectModel>>,
    /// ESP sprite sheets (RDT offsets 18–20) for `SCE_ESPR_ON` sprites.
    sprite_sheets: Vec<EspAnimation>,
    /// `emd0` folder next to the RDT folder (enemy `EM0xx.EMD` / `.TIM`).
    emd_dir: Option<PathBuf>,
}

impl ScriptHost for Gameplay {
    fn aot(&mut self) -> &mut AotManager {
        &mut self.aot
    }

    fn player(&mut self) -> &mut Player {
        &mut self.player
    }

    /// Go `RemoveCollisionEntity`. Go removes from a copy of its slice header,
    /// which shifts the following elements and leaves the last one duplicated
    /// in the room; Rust removes exactly the element with that SCA index.
    fn disable_collision(&mut self, id: usize) {
        self.collision.retain(|entity| entity.index != id);
    }

    /// Go `ChangeCamera` with `ClampNewCameraId`.
    fn change_camera(&mut self, camera: usize) {
        self.camera_request = Some(camera.min(self.camera_count.saturating_sub(1)));
    }
}

/// Go `LoadRDTFile` also reads the room's messages and floor sounds, then
/// discards them. Rust reads them too and reports what it found.
fn report_room_data(rdt: &RdtFile) {
    match crate::fileio::msg::parse_room_messages(rdt) {
        Ok(messages) => println!("Room messages: {}", messages.len()),
        Err(error) => eprintln!("Room messages unreadable: {error}"),
    }
    match crate::fileio::flr::parse_floor_sounds(rdt) {
        Ok(sounds) => println!("Floor sound areas: {}", sounds.len()),
        Err(error) => eprintln!("Floor sounds unreadable: {error}"),
    }
}

impl Gameplay {
    /// Reads the room's gameplay sections. A section that cannot be read is
    /// logged and left empty, so the room still opens. The scripts run later,
    /// in `ScriptVm::load_room`.
    pub fn load(rdt: &RdtFile, position: [f32; 3], yaw_degrees: f32) -> Self {
        let collision = parse_sca(rdt).unwrap_or_else(|error| {
            eprintln!("Collision disabled: {error}");
            Vec::new()
        });
        let switches = parse_rvd(rdt).unwrap_or_else(|error| {
            eprintln!("Automatic camera switching disabled: {error}");
            Vec::new()
        });
        report_room_data(rdt);
        let (init, room) = load_scripts(rdt);
        let script = |result: Result<Script, String>| {
            result.unwrap_or_else(|error| {
                eprintln!("Room script disabled: {error}");
                Script::default()
            })
        };
        Self {
            player: Player::new(position, yaw_degrees),
            collision,
            switches: CameraSwitches::new(switches, rdt.cameras.len()),
            aot: AotManager::default(),
            init_script: Rc::new(script(init)),
            room_script: Rc::new(script(room)),
            camera_count: rdt.cameras.len(),
            camera_request: None,
            last_event: None,
            player_number: rdt.identity.map_or(0, |identity| identity.player),
            object_models: parse_room_object_models(rdt),
            sprite_sheets: parse_room_esp(rdt).unwrap_or_else(|error| {
                eprintln!("Room sprites disabled: {error}");
                Vec::new()
            }),
            emd_dir: find_emd_dir(rdt.path()),
        }
    }

    /// Runs the init script and prepares the room script (Go
    /// `initScriptOnRoomLoad`), then logs what the scripts placed.
    fn start_scripts(&mut self, vm: &mut ScriptVm) {
        let (init, room) = (Rc::clone(&self.init_script), Rc::clone(&self.room_script));
        vm.load_room(&init, &room, self);
        self.aot.remove_picked_items(|index| vm.item_picked(index));
        println!(
            "Gameplay: {} collision shapes, {} camera-switch regions, {} doors, {} items, {} triggers, {} sprites, {} enemies, {} objects",
            self.collision.len(),
            self.switches.region_count(),
            self.aot.doors.len(),
            self.aot.items.len(),
            self.aot.triggers.len(),
            self.aot.sprites.len(),
            self.aot.enemies.len(),
            self.aot.objects.len()
        );
        for door in &self.aot.doors {
            println!(
                "  door AOT {}: -> {} camera {}, position {:?}, direction {}",
                door.aot,
                door.room_filename(self.player_number),
                door.camera,
                door.next_position,
                door.next_dir
            );
        }
    }

    /// One frame of room script plus Go `handleEventTrigger`. Go starts the
    /// event on every frame the player stands in it, restarting its thread
    /// each time; Rust starts it once when the player enters the area.
    fn run_scripts(&mut self, vm: &mut ScriptVm, elapsed_seconds: f64) {
        let [x, _, z] = self.player.position;
        let event = self
            .aot
            .trigger_at(x, z)
            .filter(|trigger| trigger.header.id == AOT_EVENT)
            .map(|trigger| (trigger.header.aot, trigger.data));
        if let Some((slot, data)) = event {
            if self.last_event != Some(slot) {
                vm.exec_event(&self.room_script, data[0], data[3]);
            }
        }
        self.last_event = event.map(|(slot, _)| slot);
        let room = Rc::clone(&self.room_script);
        vm.update(&room, elapsed_seconds, self);
        self.aot.remove_picked_items(|index| vm.item_picked(index));
    }

    /// Same probes as doors: the player's centre and `DOOR_REACH` ahead.
    fn item_at_player(&self) -> Option<&ItemAot> {
        self.aot
            .item_at(&[self.player.position, self.player.point_ahead(DOOR_REACH)])
    }

    /// Takes the item the player stands at or faces. Go has no pickup: Rust
    /// adds it to the inventory, records its `ItemPickedIndex` so it does not
    /// come back, and hides its model. Returns false when there is no item
    /// or the inventory is full.
    fn pick_up_item(&mut self, vm: &mut ScriptVm, inventory: &mut Inventory) -> bool {
        let Some(item) = self.item_at_player().cloned() else {
            return false;
        };
        let Some(slot) = inventory.add(item.item_id, item.amount) else {
            println!(
                "Inventory full: item {} (amount {}) stays in the room",
                item.item_id, item.amount
            );
            return true;
        };
        vm.mark_item_picked(item.picked_index);
        self.aot.remove_picked_items(|index| vm.item_picked(index));
        println!(
            "Picked up item {} ×{} (AOT {}, picked flag {}) into inventory slot {slot}",
            item.item_id, item.amount, item.header.aot, item.picked_index
        );
        let carried: Vec<String> = inventory
            .slots()
            .iter()
            .filter(|slot| slot.id != 0)
            .map(|slot| format!("{}×{}", slot.id, slot.amount))
            .collect();
        println!("Inventory: {}", carried.join(", "));
        true
    }

    /// Go `GetDoorNearPlayer`, extended with a point in front of the player.
    /// Most door areas overlap a wall, and the player's centre stops at the
    /// wall edge: in ROOM1010 the wall starts 21 units before the door back
    /// to ROOM1000, so the centre alone can never reach it. Checking
    /// `DOOR_REACH` units ahead too, the player opens a door by facing it.
    fn door_at_player(&self) -> Option<&Door> {
        self.aot
            .door_at(&[self.player.position, self.player.point_ahead(DOOR_REACH)])
    }
}

/// `data/Pl0/emd0` for `data/Pl0/Rdt/ROOMxxxx.RDT`. The GOG install uses
/// `emd0`; Go's paths spell it `EMD0` / `Emd0`, so those are tried too.
fn find_emd_dir(rdt_path: &Path) -> Option<PathBuf> {
    let player_dir = rdt_path.parent()?.parent()?;
    ["emd0", "EMD0", "Emd0"]
        .iter()
        .map(|name| player_dir.join(name))
        .find(|path| path.is_dir())
}

/// One enemy kind loaded for the room: GPU mesh plus skeleton and animations.
struct EnemyModel {
    renderer: ModelRenderer,
    model: PldModel,
    /// EDD table the enemy stands in (`standing_pose`).
    pose: Option<usize>,
}

/// Animation state of one placed enemy (by `SCE_EM_SET` slot).
struct EnemyInstance {
    kind: u8,
    animation: Animation,
    bones: Vec<Mat4>,
}

/// Loads `EM0xx.EMD` for `kind` (the `SCE_EM_SET` `Id` byte). Errors are
/// logged once by the caller storing `None`.
fn load_enemy_model(
    emd_dir: Option<&Path>,
    kind: u8,
    view_projection: Mat4,
    light: ModelLight,
) -> Option<EnemyModel> {
    let name = emd_filename(kind);
    let Some(dir) = emd_dir else {
        eprintln!("Enemy {name}: no emd0 folder next to the RDT folder");
        return None;
    };
    let model = match load_emd(&dir.join(&name)) {
        Ok(model) => model,
        Err(error) => {
            eprintln!("Enemy {name}: {error}");
            return None;
        }
    };
    let mut renderer = match ModelRenderer::from_mesh(
        &model.vertices,
        &model.components,
        &model.texture,
        &format!("enemy {name} TIM"),
    ) {
        Ok(renderer) => renderer,
        Err(error) => {
            eprintln!("Enemy {name}: {error}");
            return None;
        }
    };
    renderer.set_view_projection(view_projection);
    renderer.set_light(light);
    let pose = standing_pose(&model.animations, &model.frames);
    println!(
        "Enemy model {name}: {} bones, {} vertices, {} animations, standing pose {pose:?}",
        model.skeleton.relative_positions.len(),
        model.vertices.len(),
        model.animations.len()
    );
    Some(EnemyModel {
        renderer,
        model,
        pose,
    })
}

/// Animated model state owned by the event loop.
struct ModelScene {
    overlay: ModelOverlay,
    renderer: ModelRenderer,
    masks: MaskRenderer,
    /// Background of the active camera, kept to rebuild masks on resize.
    background: AdtImage,
    animation: Animation,
    /// Pose shown: `None` is the neutral skeleton.
    pose: Option<usize>,
    bones: Vec<Mat4>,
    gameplay: Option<Gameplay>,
    /// Script flags and variables persist across rooms (Go `ScriptDef`).
    vm: ScriptVm,
    inventory: Inventory,
    /// GPU meshes of the room's object models, by object index; created on
    /// first use and dropped on a room change.
    /// `None` marks an object whose mesh could not be built (logged once).
    object_renderers: HashMap<u8, Option<ModelRenderer>>,
    /// Active camera matrix and light, applied to the object meshes.
    view_projection: Mat4,
    light: ModelLight,
    /// Active camera, kept to orient sprites created after a camera change.
    camera: Option<RdtCamera>,
    /// Room sprite renderer, created on first use and dropped on a room
    /// change; `Some(None)` marks a room whose sprites could not be set up.
    sprites: Option<Option<SpriteRenderer>>,
    /// Enemy kinds loaded for the room, shared by every enemy of that kind;
    /// `None` marks a kind that failed to load (logged once). Dropped on a
    /// room change.
    enemy_models: HashMap<u8, Option<EnemyModel>>,
    enemy_instances: HashMap<u8, EnemyInstance>,
    /// Active camera index, for the debug overlay's camera switches.
    camera_index: usize,
    /// Go's debug entities, toggled with F1; the renderer is created on the
    /// first toggle, `Some(None)` if that failed.
    debug_enabled: bool,
    debug: Option<Option<DebugRenderer>>,
}

impl ModelScene {
    fn update(&mut self, elapsed_seconds: f64) {
        if let Some(gameplay) = self.gameplay.as_ref() {
            self.pose = gameplay.player.pose;
            self.overlay.placement = Placement {
                position: gameplay.player.position,
                yaw_degrees: gameplay.player.rotation_degrees,
            };
        }
        let model = &self.overlay.model;
        self.animation.update(
            self.pose,
            crate::world::pose_plays_reversed(self.pose),
            &model.animations,
            elapsed_seconds,
        );
        let frame = self
            .animation
            .current_frame()
            .and_then(|index| model.frames.get(index));
        bone_transforms(&model.skeleton, frame, &mut self.bones);
        self.upload_objects();
        self.update_sprites(elapsed_seconds);
        self.update_enemies(elapsed_seconds);
        self.update_debug();
    }

    /// F1: shows or hides Go's debug entities.
    fn toggle_debug(&mut self) {
        self.debug_enabled = !self.debug_enabled;
        println!(
            "Debug overlay {}: red collision, magenta slopes, green camera switches, blue doors, cyan items/triggers, yellow enemies",
            if self.debug_enabled { "on" } else { "off" }
        );
    }

    /// Rebuilds the overlay from the current room state (Go builds it at room
    /// load and on camera changes; Rust follows script changes too).
    fn update_debug(&mut self) {
        if !self.debug_enabled {
            return;
        }
        let Some(gameplay) = self.gameplay.as_ref() else {
            return;
        };
        let renderer = self.debug.get_or_insert_with(|| {
            DebugRenderer::new()
                .map_err(|error| eprintln!("Debug overlay disabled: {error}"))
                .ok()
        });
        let Some(renderer) = renderer.as_mut() else {
            return;
        };
        let camera_switches = gameplay.switches.regions_for(self.camera_index);
        let doors: Vec<_> = gameplay.aot.doors.iter().map(|door| door.corners).collect();
        let triggers: Vec<_> = gameplay
            .aot
            .items
            .iter()
            .map(|item| item.corners)
            .chain(gameplay.aot.triggers.iter().map(|trigger| trigger.corners))
            .collect();
        let enemies: Vec<_> = gameplay
            .aot
            .enemies
            .iter()
            .map(|enemy| enemy.position.map(f32::from))
            .collect();
        renderer.set_mesh(DebugMesh::build(&DebugScene {
            collision: &gameplay.collision,
            camera_switches: &camera_switches,
            doors: &doors,
            triggers: &triggers,
            enemies: &enemies,
        }));
    }

    /// Loads each enemy kind once and animates every enemy placed by
    /// `SCE_EM_SET` in its standing pose. Enemies do not move or collide:
    /// Go has no enemy movement, AI or collision either.
    fn update_enemies(&mut self, elapsed_seconds: f64) {
        let Some(gameplay) = self.gameplay.as_ref() else {
            return;
        };
        let enemies = &gameplay.aot.enemies;
        for enemy in enemies.iter().filter(|enemy| enemy.id != 0) {
            if !self.enemy_models.contains_key(&enemy.id) {
                let model = load_enemy_model(
                    gameplay.emd_dir.as_deref(),
                    enemy.id,
                    self.view_projection,
                    self.light,
                );
                self.enemy_models.insert(enemy.id, model);
            }
        }
        self.enemy_instances.retain(|slot, instance| {
            enemies
                .iter()
                .any(|enemy| enemy.aot == *slot && enemy.id == instance.kind)
        });
        for enemy in enemies {
            let Some(Some(model)) = self.enemy_models.get(&enemy.id) else {
                continue;
            };
            let instance = self
                .enemy_instances
                .entry(enemy.aot)
                .or_insert_with(|| EnemyInstance {
                    kind: enemy.id,
                    animation: Animation::new(),
                    bones: Vec::new(),
                });
            instance
                .animation
                .update(model.pose, false, &model.model.animations, elapsed_seconds);
            let frame = instance
                .animation
                .current_frame()
                .and_then(|index| model.model.frames.get(index));
            bone_transforms(&model.model.skeleton, frame, &mut instance.bones);
        }
    }

    /// Builds the room's sprite sheets once, then follows the script's sprite
    /// list and advances the animations (Go `advanceSpriteFrame`).
    fn update_sprites(&mut self, elapsed_seconds: f64) {
        let Some(gameplay) = self.gameplay.as_ref() else {
            return;
        };
        if self.sprites.is_none() {
            let renderer = match SpriteRenderer::new(&gameplay.sprite_sheets) {
                Ok(mut renderer) => {
                    if let Some(camera) = self.camera.as_ref() {
                        renderer.set_camera(camera, self.view_projection);
                    }
                    println!(
                        "Room sprites: {} ESP sheets uploaded",
                        renderer.sheet_count()
                    );
                    Some(renderer)
                }
                Err(error) => {
                    eprintln!("Room sprites disabled: {error}");
                    None
                }
            };
            self.sprites = Some(renderer);
        }
        if let Some(Some(sprites)) = self.sprites.as_mut() {
            sprites.set_sprites(&gameplay.aot.sprites);
            sprites.update(elapsed_seconds);
        }
    }

    /// Go `SetItemEntity`: builds the mesh of every placed object once.
    /// Object index 255 is skipped as in Go; an index without a model is
    /// logged once (Go would index out of range).
    fn upload_objects(&mut self) {
        let Some(gameplay) = self.gameplay.as_ref() else {
            return;
        };
        for object in &gameplay.aot.objects {
            let index = object.object_index;
            if index == NO_MODEL || self.object_renderers.contains_key(&index) {
                continue;
            }
            let Some(Some(model)) = gameplay.object_models.get(usize::from(index)) else {
                eprintln!("Object {index}: the room has no model with that index");
                self.object_renderers.insert(index, None);
                continue;
            };
            match ModelRenderer::from_mesh(
                &model.vertices,
                &model.components,
                &model.texture,
                &format!("room object {index} TIM"),
            ) {
                Ok(mut renderer) => {
                    renderer.set_view_projection(self.view_projection);
                    renderer.set_light(self.light);
                    self.object_renderers.insert(index, Some(renderer));
                }
                Err(error) => {
                    eprintln!("Object {index}: {error}");
                    self.object_renderers.insert(index, None);
                }
            }
        }
    }

    /// Moves the player and runs the room script; returns the camera to
    /// switch to: one asked for by the script (`CUT_CHG`), else the RVD
    /// region the player entered (Go `HandleCameraSwitch`).
    fn step_player(&mut self, input: PlayerInput, seconds: f32, camera: usize) -> Option<usize> {
        let gameplay = self.gameplay.as_mut()?;
        gameplay.player.update(input, &gameplay.collision, seconds);
        let region = gameplay
            .switches
            .region(gameplay.player.position, camera)
            .map(|region| usize::from(region.cam1));
        gameplay.run_scripts(&mut self.vm, f64::from(seconds));
        gameplay.camera_request.take().or(region)
    }

    /// Points the model and masks at a camera. Nothing changes on error.
    fn set_camera(
        &mut self,
        rdt: &crate::fileio::rdt::RdtFile,
        camera_index: usize,
        background: AdtImage,
        aspect: f32,
        fit: [f32; 2],
    ) -> Result<(), String> {
        let camera = rdt.camera(camera_index)?;
        let view_projection = self.renderer.prepare_camera(camera, aspect, fit)?;
        if let Err(error) = self.masks.update(
            &background,
            rdt.masks(camera_index),
            camera,
            &view_projection,
            fit,
        ) {
            eprintln!("Camera {camera_index}: masks disabled: {error}");
        }
        self.renderer.set_view_projection(view_projection);
        let light = match crate::fileio::lit::camera_light(rdt, camera_index) {
            Ok(light) => ModelLight::from_camera(&light),
            Err(error) => {
                eprintln!("Camera {camera_index}: lighting disabled: {error}");
                ModelLight::FULL
            }
        };
        self.renderer.set_light(light);
        self.view_projection = view_projection;
        self.light = light;
        for object in self.object_renderers.values_mut().flatten() {
            object.set_view_projection(view_projection);
            object.set_light(light);
        }
        for enemy in self.enemy_models.values_mut().flatten() {
            enemy.renderer.set_view_projection(view_projection);
            enemy.renderer.set_light(light);
        }
        if let Some(Some(sprites)) = self.sprites.as_mut() {
            sprites.set_camera(camera, view_projection);
        }
        self.camera = Some(*camera);
        self.camera_index = camera_index;
        self.background = background;
        Ok(())
    }

    fn render(&self) {
        unsafe {
            gl::DepthMask(gl::TRUE);
            gl::Clear(gl::DEPTH_BUFFER_BIT);
        }
        self.masks.render();
        if let Some(gameplay) = self.gameplay.as_ref() {
            for object in &gameplay.aot.objects {
                let Some(Some(renderer)) = self.object_renderers.get(&object.object_index) else {
                    continue;
                };
                let yaw_degrees = object
                    .rotation_degrees
                    .unwrap_or_else(|| script_direction_degrees(object.direction[1]));
                renderer.render(
                    &Placement {
                        position: object.position.map(f32::from),
                        yaw_degrees,
                    },
                    &[],
                );
            }
        }
        if let Some(gameplay) = self.gameplay.as_ref() {
            for enemy in &gameplay.aot.enemies {
                let (Some(Some(model)), Some(instance)) = (
                    self.enemy_models.get(&enemy.id),
                    self.enemy_instances.get(&enemy.aot),
                ) else {
                    continue;
                };
                model.renderer.render(
                    &Placement {
                        position: enemy.position.map(f32::from),
                        // 12-bit direction; values past 4096 wrap.
                        yaw_degrees: script_direction_degrees(enemy.dir_y as i16),
                    },
                    &instance.bones,
                );
            }
        }
        self.renderer.render(&self.overlay.placement, &self.bones);
        if let Some(Some(sprites)) = self.sprites.as_ref() {
            sprites.render();
        }
        if let (true, Some(Some(debug))) = (self.debug_enabled, self.debug.as_ref()) {
            debug.render(&self.view_projection);
        }
    }
}

pub struct RdtCameraSource {
    pub session: RdtCameraSession,
    pub initial: RdtCameraImage,
    pub model: Option<ModelOverlay>,
    pub gameplay: Option<Gameplay>,
}

/// Menus (Etapa 18): where the menu pictures are and whether the program
/// starts on the title menu (`--game`) or directly in the room (`--play`).
pub struct UiConfig {
    pub common_data: Option<PathBuf>,
    pub start_in_menu: bool,
}

pub fn run(source: TextureSource) -> AppResult<()> {
    run_with_ui(source, None)
}

/// Menu pictures, their state machine and the 2D renderer that shows them.
struct MenuLayer {
    resources: MenuResources,
    flow: MenuFlow,
    renderer: Renderer,
}

impl MenuLayer {
    fn new(config: &UiConfig, drawable: (u32, u32)) -> Result<Self, String> {
        let dir = config
            .common_data
            .as_deref()
            .ok_or_else(|| "no Common/Data folder was found next to the RDT".to_owned())?;
        let resources = MenuResources::load(dir)?;
        let renderer = Renderer::from_rgba(
            drawable.0,
            drawable.1,
            resources.screen.width() as u32,
            resources.screen.height() as u32,
            resources.screen.rgba().to_vec(),
            "menu screen",
        )?;
        let state = if config.start_in_menu {
            GameState::MainMenu
        } else {
            GameState::MainGame
        };
        println!("Menus loaded from {}", dir.display());
        Ok(Self {
            resources,
            flow: MenuFlow::new(state),
            renderer,
        })
    }

    /// Redraws the menu picture when it changed and uploads it in place.
    fn refresh(&mut self, inventory: &Inventory) {
        let MenuResources { images, screen } = &mut self.resources;
        if self.flow.draw(screen, images, inventory) {
            if let Err(error) = self.renderer.update_texture(screen.rgba()) {
                eprintln!("Could not update the menu screen: {error}");
            }
        }
    }
}

pub fn run_with_ui(source: TextureSource, ui: Option<UiConfig>) -> AppResult<()> {
    let sdl = sdl2::init().map_err(|error| sdl_error("initialize SDL2", error))?;
    let video = sdl
        .video()
        .map_err(|error| sdl_error("initialize SDL2 video", error))?;

    configure_opengles(&video);

    let window = video
        .window("OpenBiohazard2-Rust", WINDOW_WIDTH, WINDOW_HEIGHT)
        .position_centered()
        .resizable()
        .opengl()
        .build()
        .map_err(|error| sdl_error("create the OpenGL ES window", error.to_string()))?;

    let gl_context = window
        .gl_create_context()
        .map_err(|error| sdl_error("create the OpenGL ES context", error))?;
    window
        .gl_make_current(&gl_context)
        .map_err(|error| sdl_error("make the OpenGL ES context current", error))?;
    configure_vsync(&video);

    gl::load_with(|name| video.gl_get_proc_address(name) as *const _);
    print_graphics_information(&video);

    let (drawable_width, drawable_height) = window.drawable_size();
    let mut active_camera = None;
    let mut model_overlay = None;
    let mut initial_background = None;
    let mut renderer = match source {
        TextureSource::Png(path) => Renderer::new(drawable_width, drawable_height, path)
            .map_err(|error| sdl_error("load the PNG texture", error))?,
        TextureSource::Rgba {
            width,
            height,
            pixels,
            description,
        } => Renderer::from_rgba(
            drawable_width,
            drawable_height,
            width,
            height,
            pixels,
            &description,
        )
        .map_err(|error| sdl_error("load the ADT texture", error))?,
        TextureSource::RdtCamera(source) => {
            let RdtCameraSource {
                session,
                initial,
                model,
                gameplay,
            } = *source;
            let camera_index = initial.camera_index;
            let description = format!(
                "{} camera {camera_index} -> {} entry {}",
                session.rdt().path().display(),
                session.archive_path().display(),
                initial.image_index
            );
            let renderer = Renderer::from_rgba(
                drawable_width,
                drawable_height,
                initial.image.width(),
                initial.image.height(),
                initial.image.to_rgba(),
                &description,
            )
            .map_err(|error| sdl_error("load the initial RDT camera texture", error))?;
            active_camera = Some((session, camera_index));
            model_overlay = model.map(|model| (model, gameplay));
            initial_background = Some(initial.image);
            renderer
        }
    };
    let mut model_renderer = if let Some((overlay, gameplay)) = model_overlay {
        let Some((session, camera_index)) = active_camera.as_ref() else {
            return Err(sdl_error(
                "initialize PLD model",
                "model overlay requires an RDT camera",
            )
            .into());
        };
        let model = ModelRenderer::new(&overlay.model, video.gl_attr().depth_size())
            .map_err(|error| sdl_error("initialize the PLD model renderer", error))?;
        let masks = MaskRenderer::new()
            .map_err(|error| sdl_error("initialize the camera mask renderer", error))?;
        let background = initial_background
            .take()
            .ok_or_else(|| sdl_error("initialize camera masks", "missing initial background"))?;
        let mut scene = ModelScene {
            overlay,
            renderer: model,
            masks,
            background: background.clone(),
            animation: Animation::new(),
            pose: None,
            bones: Vec::new(),
            gameplay,
            vm: ScriptVm::new(),
            inventory: Inventory::new(),
            object_renderers: HashMap::new(),
            view_projection: crate::math::identity(),
            light: ModelLight::FULL,
            camera: None,
            sprites: None,
            enemy_models: HashMap::new(),
            enemy_instances: HashMap::new(),
            camera_index: *camera_index,
            // OBH2_DEBUG_OVERLAY=1 starts with the overlay on (no F1 on the
            // Console Zero).
            debug_enabled: std::env::var_os("OBH2_DEBUG_OVERLAY").is_some_and(|value| value == "1"),
            debug: None,
        };
        if let Some(gameplay) = scene.gameplay.as_mut() {
            gameplay.start_scripts(&mut scene.vm);
        }
        scene
            .set_camera(
                session.rdt(),
                *camera_index,
                background,
                renderer.image_aspect(),
                renderer.fit_scale(),
            )
            .map_err(|error| sdl_error("set the initial model camera", error))?;
        Some(scene)
    } else {
        None
    };
    let mut events = sdl
        .event_pump()
        .map_err(|error| sdl_error("create the SDL2 event pump", error))?;
    let timer = sdl
        .timer()
        .map_err(|error| sdl_error("initialize the SDL2 timer", error))?;
    let mut last_ticks = timer.ticks64();
    // Game controllers (Console Zero / USB pads). Missing support is not fatal.
    let controller_subsystem = sdl.game_controller().ok();
    let mut controllers: Vec<GameController> = Vec::new();
    let mut exit_hold_seconds = 0.0_f64;
    let mut action_was_down = false;
    let mut menu_buttons_before = MenuButtons::default();
    // Menus need the game scene (inventory) and the user's menu pictures.
    let mut menus = match (ui.as_ref(), model_renderer.as_ref()) {
        (Some(config), Some(_)) => match MenuLayer::new(config, window.drawable_size()) {
            Ok(layer) => Some(layer),
            Err(error) => {
                eprintln!("Menus disabled: {error}");
                None
            }
        },
        _ => None,
    };

    'main_loop: loop {
        for event in events.poll_iter() {
            match event {
                Event::Quit { .. }
                | Event::KeyDown {
                    keycode: Some(Keycode::Escape),
                    repeat: false,
                    ..
                } => break 'main_loop,
                Event::ControllerDeviceAdded { which, .. } => {
                    if let Some(subsystem) = controller_subsystem.as_ref() {
                        match subsystem.open(which) {
                            Ok(controller) => {
                                println!("Controller connected: {}", controller.name());
                                controllers.push(controller);
                            }
                            Err(error) => eprintln!("Could not open controller {which}: {error}"),
                        }
                    }
                }
                Event::ControllerDeviceRemoved { which, .. } => {
                    controllers.retain(|controller| controller.instance_id() != which);
                }
                Event::KeyDown {
                    keycode: Some(Keycode::F1),
                    repeat: false,
                    ..
                } => {
                    if let Some(scene) = model_renderer.as_mut() {
                        scene.toggle_debug();
                    }
                }
                Event::KeyDown {
                    keycode: Some(Keycode::PageUp),
                    repeat: false,
                    ..
                } if in_game(&menus) => {
                    if let Some(active_camera) = active_camera.as_mut() {
                        switch_camera(
                            active_camera,
                            &mut renderer,
                            model_renderer.as_mut(),
                            CameraDirection::Previous,
                        );
                    }
                }
                Event::KeyDown {
                    keycode: Some(Keycode::PageDown),
                    repeat: false,
                    ..
                } if in_game(&menus) => {
                    if let Some(active_camera) = active_camera.as_mut() {
                        switch_camera(
                            active_camera,
                            &mut renderer,
                            model_renderer.as_mut(),
                            CameraDirection::Next,
                        );
                    }
                }
                Event::KeyDown {
                    keycode: Some(Keycode::Left),
                    repeat: false,
                    ..
                } if !playing(&model_renderer) => {
                    if let Some(active_camera) = active_camera.as_mut() {
                        switch_camera(
                            active_camera,
                            &mut renderer,
                            model_renderer.as_mut(),
                            CameraDirection::Previous,
                        );
                    }
                }
                Event::KeyDown {
                    keycode: Some(Keycode::Right),
                    repeat: false,
                    ..
                } if !playing(&model_renderer) => {
                    if let Some(active_camera) = active_camera.as_mut() {
                        switch_camera(
                            active_camera,
                            &mut renderer,
                            model_renderer.as_mut(),
                            CameraDirection::Next,
                        );
                    }
                }
                Event::Window {
                    win_event: WindowEvent::Resized(..) | WindowEvent::SizeChanged(..),
                    ..
                } => {
                    let (drawable_width, drawable_height) = window.drawable_size();
                    renderer.resize(drawable_width, drawable_height);
                    if let Some(menus) = menus.as_mut() {
                        menus.renderer.resize(drawable_width, drawable_height);
                    }
                    if let (Some(scene), Some((session, camera_index))) =
                        (model_renderer.as_mut(), active_camera.as_ref())
                    {
                        let background = scene.background.clone();
                        if let Err(error) = scene.set_camera(
                            session.rdt(),
                            *camera_index,
                            background,
                            renderer.image_aspect(),
                            renderer.fit_scale(),
                        ) {
                            eprintln!("Could not update the 3D view after resize: {error}");
                        }
                    }
                }
                _ => {}
            }
        }

        let now = timer.ticks64();
        let elapsed_seconds = (now.saturating_sub(last_ticks)) as f64 / 1000.0;
        last_ticks = now;

        let (input, exit_combo) = read_input(&events, &controllers);
        exit_hold_seconds = if exit_combo {
            exit_hold_seconds + elapsed_seconds
        } else {
            0.0
        };
        if exit_hold_seconds >= 1.0 {
            break 'main_loop;
        }

        // Menus (Go game-state machine). While a menu is open the room is
        // paused: no movement, scripts or animation.
        let menu_buttons = read_menu_buttons(&events, &controllers);
        let menu_input = menu_buttons.pressed_since(menu_buttons_before);
        menu_buttons_before = menu_buttons;
        if let (Some(layer), Some(scene)) = (menus.as_mut(), model_renderer.as_ref()) {
            let state_before = layer.flow.state();
            if layer.flow.update(menu_input, elapsed_seconds) {
                layer.refresh(&scene.inventory);
            }
            let state = layer.flow.state();
            if state != state_before {
                println!("Game state: {state_before:?} -> {state:?}");
            }
            if state != GameState::MainGame || state_before != GameState::MainGame {
                // Leaving a menu this frame must not also pick up or open.
                action_was_down = true;
                layer.renderer.render();
                window.gl_swap_window();
                continue;
            }
        }
        // Large gaps (loading a camera) must not teleport the player.
        let step = elapsed_seconds.min(0.1) as f32;
        if let (Some(scene), Some(active)) = (model_renderer.as_mut(), active_camera.as_mut()) {
            if let Some(target) = scene.step_player(input, step, active.1) {
                if target != active.1 && target < active.0.camera_count() {
                    change_camera(active, &mut renderer, Some(scene), target);
                }
            }
            let action_pressed = input.action && !action_was_down;
            // An item in reach is taken before a door is opened.
            let took_item = action_pressed
                && scene.gameplay.as_mut().is_some_and(|gameplay| {
                    gameplay.pick_up_item(&mut scene.vm, &mut scene.inventory)
                });
            let door = scene
                .gameplay
                .as_ref()
                .filter(|_| action_pressed && !took_item)
                .and_then(Gameplay::door_at_player)
                .cloned();
            if let Some(door) = door {
                change_room(active, &mut renderer, scene, &door);
            }
        }
        action_was_down = input.action;

        renderer.render();
        if let Some(scene) = model_renderer.as_mut() {
            scene.update(elapsed_seconds);
            scene.render();
        }
        window.gl_swap_window();
    }

    drop(menus);
    drop(model_renderer);
    drop(renderer);
    drop(gl_context);
    Ok(())
}

fn in_game(menus: &Option<MenuLayer>) -> bool {
    match menus {
        Some(layer) => layer.flow.state() == GameState::MainGame,
        None => true,
    }
}

/// Held menu buttons (Go `client/inputhandler.go`): arrows, Enter (action),
/// Tab (inventory). Space / Left Ctrl also confirm, as in the room. On a
/// controller: D-pad, A (confirm), Start (inventory, unless Select is held for
/// the exit combination) and B (leave the inventory).
#[derive(Clone, Copy, Default)]
struct MenuButtons(MenuInput);

impl MenuButtons {
    fn pressed_since(self, before: MenuButtons) -> MenuInput {
        let (now, was) = (self.0, before.0);
        MenuInput {
            up: now.up && !was.up,
            down: now.down && !was.down,
            left: now.left && !was.left,
            right: now.right && !was.right,
            action: now.action && !was.action,
            inventory: now.inventory && !was.inventory,
            back: now.back && !was.back,
        }
    }
}

fn read_menu_buttons(events: &sdl2::EventPump, controllers: &[GameController]) -> MenuButtons {
    let keys = events.keyboard_state();
    let mut held = MenuInput {
        up: keys.is_scancode_pressed(Scancode::Up),
        down: keys.is_scancode_pressed(Scancode::Down),
        left: keys.is_scancode_pressed(Scancode::Left),
        right: keys.is_scancode_pressed(Scancode::Right),
        action: keys.is_scancode_pressed(Scancode::Return)
            || keys.is_scancode_pressed(Scancode::Space)
            || keys.is_scancode_pressed(Scancode::LCtrl),
        inventory: keys.is_scancode_pressed(Scancode::Tab),
        back: keys.is_scancode_pressed(Scancode::Backspace)
            && !keys.is_scancode_pressed(Scancode::Return),
    };
    for pad in controllers {
        held.up |= pad.button(Button::DPadUp);
        held.down |= pad.button(Button::DPadDown);
        held.left |= pad.button(Button::DPadLeft);
        held.right |= pad.button(Button::DPadRight);
        held.action |= pad.button(Button::A);
        held.inventory |= pad.button(Button::Start) && !pad.button(Button::Back);
        held.back |= pad.button(Button::B);
    }
    MenuButtons(held)
}

fn playing(scene: &Option<ModelScene>) -> bool {
    scene.as_ref().is_some_and(|scene| scene.gameplay.is_some())
}

/// Keyboard arrows / controller D-pad and left stick drive the tank
/// controls. START+SELECT held together reports the exit combination used
/// by the Console Zero launcher.
fn read_input(events: &sdl2::EventPump, controllers: &[GameController]) -> (PlayerInput, bool) {
    let keys = events.keyboard_state();
    let mut input = PlayerInput {
        forward: keys.is_scancode_pressed(Scancode::Up),
        backward: keys.is_scancode_pressed(Scancode::Down),
        left: keys.is_scancode_pressed(Scancode::Left),
        right: keys.is_scancode_pressed(Scancode::Right),
        action: keys.is_scancode_pressed(Scancode::Space)
            || keys.is_scancode_pressed(Scancode::LCtrl),
    };
    let mut exit_combo =
        keys.is_scancode_pressed(Scancode::Return) && keys.is_scancode_pressed(Scancode::Backspace);
    const DEAD_ZONE: i16 = 16_000;
    for pad in controllers {
        let x = pad.axis(Axis::LeftX);
        let y = pad.axis(Axis::LeftY);
        input.forward |= pad.button(Button::DPadUp) || y < -DEAD_ZONE;
        input.backward |= pad.button(Button::DPadDown) || y > DEAD_ZONE;
        input.left |= pad.button(Button::DPadLeft) || x < -DEAD_ZONE;
        input.right |= pad.button(Button::DPadRight) || x > DEAD_ZONE;
        input.action |= pad.button(Button::A);
        exit_combo |= pad.button(Button::Start) && pad.button(Button::Back);
    }
    (input, exit_combo)
}

fn configure_opengles(video: &sdl2::VideoSubsystem) {
    let gl_attributes = video.gl_attr();
    gl_attributes.set_accelerated_visual(true);
    if cfg!(windows) && std::env::var_os("OBH2_FORCE_GLES").is_none() {
        // Windows drivers expose desktop OpenGL; GLES contexts there depend on
        // vendor extensions or ANGLE. The renderers only use the GL 2.0 subset
        // shared with GLES 2.0, and the shaders guard `precision` with GL_ES.
        gl_attributes.set_context_profile(GLProfile::Compatibility);
        gl_attributes.set_context_version(2, 1);
    } else {
        gl_attributes.set_context_profile(GLProfile::GLES);
        gl_attributes.set_context_version(2, 0);
    }
    gl_attributes.set_double_buffer(true);
    gl_attributes.set_depth_size(16);
}

fn configure_vsync(video: &sdl2::VideoSubsystem) {
    match video.gl_set_swap_interval(SwapInterval::VSync) {
        Ok(()) => println!("SDL swap interval: VSync enabled"),
        Err(error) => eprintln!("SDL could not enable VSync; continuing without it: {error}"),
    }
}

fn print_graphics_information(video: &sdl2::VideoSubsystem) {
    let sdl_driver = video.current_video_driver();
    let vendor = gl_string(gl::VENDOR);
    let renderer = gl_string(gl::RENDERER);

    println!("SDL video driver: {sdl_driver}");
    println!("GL_VENDOR: {}", vendor.as_deref().unwrap_or("unknown"));
    println!("GL_RENDERER: {}", renderer.as_deref().unwrap_or("unknown"));
    println!(
        "GL_VERSION: {}",
        gl_string(gl::VERSION).as_deref().unwrap_or("unknown")
    );
    println!(
        "GL_SHADING_LANGUAGE_VERSION: {}",
        gl_string(gl::SHADING_LANGUAGE_VERSION)
            .as_deref()
            .unwrap_or("unknown")
    );
    println!(
        "GPU acceleration (GL_RENDERER heuristic): {}",
        acceleration_status(renderer.as_deref())
    );
}

fn acceleration_status(renderer: Option<&str>) -> &'static str {
    let Some(renderer) = renderer else {
        return "undetermined (GL_RENDERER unavailable)";
    };
    let renderer = renderer.to_ascii_lowercase();

    if [
        "llvmpipe",
        "softpipe",
        "swrast",
        "software rasterizer",
        "swiftshader",
        "lavapipe",
    ]
    .iter()
    .any(|software_name| renderer.contains(software_name))
    {
        return "software renderer detected";
    }

    if [
        "vc4",
        "v3d",
        "videocore",
        "broadcom",
        "mali",
        "adreno",
        "powervr",
        "nvidia",
        "radeon",
        "amd",
        "intel",
        "apple gpu",
    ]
    .iter()
    .any(|hardware_name| renderer.contains(hardware_name))
    {
        return "hardware renderer identified";
    }

    "undetermined (check the GL_RENDERER driver name)"
}

fn gl_string(name: u32) -> Option<String> {
    // The pointer returned by glGetString is owned by the active GL context.
    // It is copied immediately so it remains valid for the printed value.
    let value = unsafe { gl::GetString(name) };
    if value.is_null() {
        return None;
    }

    unsafe { CStr::from_ptr(value.cast()) }
        .to_str()
        .ok()
        .map(ToOwned::to_owned)
}

fn sdl_error(operation: &str, error: impl std::fmt::Display) -> io::Error {
    io::Error::other(format!("failed to {operation}: {error}"))
}

#[derive(Clone, Copy)]
enum CameraDirection {
    Previous,
    Next,
}

fn adjacent_camera_index(
    current: usize,
    count: usize,
    direction: CameraDirection,
) -> Option<usize> {
    if count == 0 || current >= count {
        return None;
    }
    match direction {
        CameraDirection::Previous => Some(if current == 0 { count - 1 } else { current - 1 }),
        CameraDirection::Next => Some(if current + 1 == count { 0 } else { current + 1 }),
    }
}

fn switch_camera(
    active_camera: &mut (RdtCameraSession, usize),
    renderer: &mut Renderer,
    scene: Option<&mut ModelScene>,
    direction: CameraDirection,
) {
    let (session, current_camera) = active_camera;
    let Some(next_camera) =
        adjacent_camera_index(*current_camera, session.camera_count(), direction)
    else {
        eprintln!("Cannot switch camera: the RDT has no valid camera selection");
        return;
    };
    if next_camera == *current_camera {
        return;
    }
    change_camera(active_camera, renderer, scene, next_camera);
}

/// Loads and shows `next_camera`. On any error the previous camera, texture
/// and masks stay active.
fn change_camera(
    active_camera: &mut (RdtCameraSession, usize),
    renderer: &mut Renderer,
    scene: Option<&mut ModelScene>,
    next_camera: usize,
) {
    let (session, current_camera) = active_camera;
    let result = (|| {
        let selection = session.load_camera(next_camera)?;
        let camera = *session.rdt().camera(next_camera)?;
        let description = format!(
            "{} camera {next_camera} -> {} entry {}",
            session.rdt().path().display(),
            session.archive_path().display(),
            selection.image_index
        );
        renderer.replace_texture(
            selection.image.width(),
            selection.image.height(),
            selection.image.to_rgba(),
            &description,
        )?;
        Ok::<_, String>((selection, camera))
    })();
    let result = result.and_then(|(selection, camera)| {
        if let Some(scene) = scene {
            let aspect = selection.image.width() as f32 / selection.image.height() as f32;
            scene.set_camera(
                session.rdt(),
                selection.camera_index,
                selection.image.clone(),
                aspect,
                renderer.fit_scale(),
            )?;
        }
        Ok((selection, camera))
    });

    match result {
        Ok((selection, camera)) => {
            *current_camera = selection.camera_index;
            println!(
                "Camera {}/{} active: roomcut entry {}, offset {}, {} compressed bytes; from={:?}, to={:?}, FOV={:.6}°, masks={}",
                selection.camera_index,
                session.camera_count(),
                selection.image_index,
                selection.entry.offset,
                selection.entry.length,
                camera.from,
                camera.to,
                camera.fov_degrees,
                camera
                    .mask_count
                    .map_or_else(|| "none".to_owned(), |count| count.to_string())
            );
        }
        Err(error) => eprintln!(
            "Could not switch to camera {next_camera}; keeping camera {} and its texture: {error}",
            *current_camera
        ),
    }
}

/// Opens `door`: loads its room, camera and gameplay sections, then places
/// the player at the door's destination (Go `HandleRoomSwitch`). On any error
/// the current room stays active.
fn change_room(
    active_camera: &mut (RdtCameraSession, usize),
    renderer: &mut Renderer,
    scene: &mut ModelScene,
    door: &Door,
) {
    let current = active_camera.0.rdt();
    let player = current.identity.map_or(0, |identity| identity.player);
    let path = current.path().with_file_name(door.room_filename(player));
    let archive_path = active_camera.0.archive_path().to_path_buf();
    let camera_index = usize::from(door.camera);
    if door.key_id != 0 {
        // Go never checks door keys. The meaning of KeyId/KeyType (lock flag
        // vs. key item) is not established in the Go reference, so the door
        // still opens; the log shows whether a matching item is carried.
        println!(
            "Door AOT {} has key id {} (carried: {}); keys are not checked, as in Go",
            door.aot,
            door.key_id,
            scene.inventory.contains(u16::from(door.key_id))
        );
    }

    let loaded = (|| {
        let rdt = RdtFile::open(&path)?;
        let yaw = script_direction_degrees(door.next_dir);
        let gameplay = Gameplay::load(&rdt, door.next_position, yaw);
        let mut session = RdtCameraSession::open(rdt, &archive_path, camera_index)?;
        let selection = session.load_camera(camera_index)?;
        Ok::<_, String>((session, selection, gameplay))
    })();
    let result = loaded.and_then(|(session, selection, gameplay)| {
        let description = format!(
            "{} camera {camera_index} -> {} entry {}",
            path.display(),
            archive_path.display(),
            selection.image_index
        );
        renderer.replace_texture(
            selection.image.width(),
            selection.image.height(),
            selection.image.to_rgba(),
            &description,
        )?;
        let aspect = selection.image.width() as f32 / selection.image.height() as f32;
        scene.set_camera(
            session.rdt(),
            camera_index,
            selection.image.clone(),
            aspect,
            renderer.fit_scale(),
        )?;
        Ok((session, selection, gameplay))
    });

    match result {
        Ok((session, selection, mut gameplay)) => {
            report_camera(&session, &selection).ok();
            gameplay.start_scripts(&mut scene.vm);
            scene.object_renderers.clear();
            scene.sprites = None;
            scene.enemy_models.clear();
            scene.enemy_instances.clear();
            println!(
                "Entered {} through door AOT {}: position {:?}, yaw {:.1}°",
                path.display(),
                door.aot,
                gameplay.player.position,
                gameplay.player.rotation_degrees
            );
            scene.gameplay = Some(gameplay);
            *active_camera = (session, camera_index);
        }
        Err(error) => eprintln!(
            "Could not open door AOT {} to {}; staying in the current room: {error}",
            door.aot,
            path.display()
        ),
    }
}

pub fn report_camera(session: &RdtCameraSession, selection: &RdtCameraImage) -> Result<(), String> {
    let camera = session.rdt().camera(selection.camera_index)?;
    println!(
        "Camera {}/{} selected: roomcut entry {}, offset {}, {} compressed bytes; flag=0x{:04x}, distance={}, from={:?}, to={:?}, FOV={:.6}°, masks={}",
        selection.camera_index,
        session.camera_count(),
        selection.image_index,
        selection.entry.offset,
        selection.entry.length,
        camera.flag,
        camera.distance_to_screen,
        camera.from,
        camera.to,
        camera.fov_degrees,
        camera
            .mask_count
            .map_or_else(|| "none".to_owned(), |count| count.to_string())
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{adjacent_camera_index, CameraDirection};

    #[test]
    fn cycles_through_nine_room_cameras_in_both_directions() {
        let mut current = 0;
        let mut visited = Vec::new();
        for _ in 0..9 {
            current = adjacent_camera_index(current, 9, CameraDirection::Next)
                .expect("valid next camera");
            visited.push(current);
        }
        assert_eq!(visited, [1, 2, 3, 4, 5, 6, 7, 8, 0]);
        assert_eq!(
            adjacent_camera_index(0, 9, CameraDirection::Previous),
            Some(8)
        );
    }

    #[test]
    fn respects_camera_counts_and_rejects_invalid_current_indices() {
        assert_eq!(adjacent_camera_index(1, 3, CameraDirection::Next), Some(2));
        assert_eq!(
            adjacent_camera_index(0, 1, CameraDirection::Previous),
            Some(0)
        );
        assert_eq!(adjacent_camera_index(0, 0, CameraDirection::Next), None);
        assert_eq!(adjacent_camera_index(3, 3, CameraDirection::Next), None);
    }
}
