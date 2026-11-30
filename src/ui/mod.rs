//! Menus and the game-state machine, migrated from Go `state/*.go`
//! (`GameStateManager`, `HandleMainMenu`, `HandleInventory`,
//! `HandleSpecialMenu`, `HandleLoadSave`, `InputHandler.HandleInventoryToggle`),
//! `ui/*` and `ui_render/*`.

pub mod health;
pub mod image;
pub mod menu;
pub mod screens;

use std::fs;
use std::path::{Path, PathBuf};

use health::HealthDisplay;
use image::{load_adt_image, load_tim_images, UiImage, SCREEN_HEIGHT, SCREEN_WIDTH};
use menu::{InventoryMenu, Menu, MenuInput};
use screens::MenuImages;

use crate::inventory::Inventory;

/// Go `updateInventoryCursorTime`: the cursor blink steps every 30 ms.
const CURSOR_STEP_MS: f64 = 30.0;

/// Go `GAME_STATE_*`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameState {
    MainMenu,
    MainGame,
    Inventory,
    LoadSave,
    SpecialMenu,
}

/// Menu state and timers (Go `MainMenuStateInput`, `SpecialMenuStateInput`,
/// `InventoryStateInput`).
#[derive(Debug, Clone)]
pub struct MenuFlow {
    state: GameState,
    main_menu: Menu,
    special_menu: Menu,
    inventory_menu: InventoryMenu,
    health: HealthDisplay,
    cursor_ms: f64,
    /// The screen must be rebuilt (Go `ImageResourcesLoaded == false` or
    /// `IsNewOption`).
    dirty: bool,
}

impl MenuFlow {
    pub fn new(state: GameState) -> Self {
        Self {
            state,
            main_menu: Menu::new(4),
            special_menu: Menu::new(2),
            inventory_menu: InventoryMenu::default(),
            health: HealthDisplay::default(),
            cursor_ms: 0.0,
            dirty: state != GameState::MainGame,
        }
    }

    pub fn state(&self) -> GameState {
        self.state
    }

    /// Go `UpdateGameState`: entering a state resets its menu.
    fn enter(&mut self, state: GameState) {
        self.state = state;
        self.dirty = true;
        match state {
            GameState::MainMenu => self.main_menu.current = 0,
            GameState::SpecialMenu => self.special_menu.current = 0,
            GameState::Inventory => self.inventory_menu.reset(),
            GameState::MainGame | GameState::LoadSave => {}
        }
    }

    /// One frame of menu logic. Returns true when the screen picture changed.
    pub fn update(&mut self, input: MenuInput, elapsed_seconds: f64) -> bool {
        match self.state {
            GameState::MainGame => {
                // Go `HandleInventoryToggle`.
                if input.inventory {
                    self.enter(GameState::Inventory);
                }
            }
            GameState::MainMenu => {
                self.main_menu.handle(input);
                if self.main_menu.selected {
                    match self.main_menu.current {
                        0 => self.enter(GameState::LoadSave),
                        1 => self.enter(GameState::MainGame),
                        2 => self.enter(GameState::SpecialMenu),
                        // "Option": Go does nothing.
                        _ => {}
                    }
                } else if self.main_menu.changed {
                    self.dirty = true;
                }
            }
            GameState::SpecialMenu => {
                self.special_menu.handle(input);
                if self.special_menu.selected {
                    // 0 = Gallery: not implemented in Go either.
                    if self.special_menu.current == 1 {
                        self.enter(GameState::MainMenu);
                    }
                } else if self.special_menu.changed {
                    self.dirty = true;
                }
            }
            GameState::LoadSave => {
                if input.action {
                    self.enter(GameState::MainMenu);
                }
            }
            GameState::Inventory => self.update_inventory(input, elapsed_seconds),
        }
        std::mem::take(&mut self.dirty)
    }

    /// Go `HandleInventory` plus the timers of `GenerateInventoryImage`.
    fn update_inventory(&mut self, input: MenuInput, elapsed_seconds: f64) {
        if input.inventory || input.back {
            self.enter(GameState::MainGame);
            return;
        }
        let menu = &mut self.inventory_menu;
        if input.action && menu.is_cursor_on_top_menu() {
            if menu.is_top_menu_exit() {
                self.enter(GameState::MainGame);
                return;
            } else if menu.is_top_menu_on_items() {
                menu.open_item_grid();
            }
        }
        menu.handle_navigation(input);
        if input.any() {
            self.dirty = true;
        }
        if self.health.update(elapsed_seconds) {
            self.dirty = true;
        }
        self.cursor_ms += elapsed_seconds * 1000.0;
        if self.inventory_menu.is_editing_items() && self.cursor_ms >= CURSOR_STEP_MS {
            self.inventory_menu.update_blink();
            self.cursor_ms = 0.0;
            self.dirty = true;
        }
    }

    /// Draws the current menu screen; returns false (nothing drawn) while in
    /// the game.
    pub fn draw(&self, screen: &mut UiImage, images: &MenuImages, inventory: &Inventory) -> bool {
        match self.state {
            GameState::MainGame => return false,
            GameState::MainMenu => screens::main_menu(screen, images, self.main_menu.current),
            GameState::SpecialMenu => {
                screens::special_menu(screen, images, self.special_menu.current)
            }
            GameState::LoadSave => screens::save_screen(screen, images),
            GameState::Inventory => screens::inventory(
                screen,
                images,
                &self.inventory_menu,
                &self.health,
                inventory,
            ),
        }
        true
    }
}

/// Menu pictures and the 320×240 screen they are drawn into.
pub struct MenuResources {
    pub images: MenuImages,
    pub screen: UiImage,
}

/// Finds `name` in `dir` ignoring case (the PC release mixes cases, and the
/// Go paths use `DATP` while this install has `Data`).
fn find_ignoring_case(dir: &Path, name: &str) -> Option<PathBuf> {
    let exact = dir.join(name);
    if exact.is_file() {
        return Some(exact);
    }
    fs::read_dir(dir)
        .ok()?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|path| {
            path.file_name()
                .and_then(|file| file.to_str())
                .is_some_and(|file| file.eq_ignore_ascii_case(name))
        })
}

/// `data/Common/Data` (or `DATP`, as in Go) next to a data root.
pub fn common_data_dir(data_root: &Path) -> Option<PathBuf> {
    let common = ["Common", "common", "COMMON"]
        .iter()
        .map(|name| data_root.join(name))
        .find(|path| path.is_dir())?;
    ["Data", "DATP", "data", "DATA", "datp"]
        .iter()
        .map(|name| common.join(name))
        .find(|path| path.is_dir())
}

impl MenuResources {
    /// Loads the five menu files once (Go reloads them on every state
    /// change).
    pub fn load(common_data: &Path) -> Result<Self, String> {
        let file = |name: &str| {
            find_ignoring_case(common_data, name)
                .ok_or_else(|| format!("{name} not found in {}", common_data.display()))
        };
        let images = MenuImages {
            title_background: load_adt_image(&file("Tit_bg.adt")?)?,
            title_text: load_tim_images(&file("tmojipal.bin")?)?,
            save_screen: load_adt_image(&file("type00.adt")?)?,
            inventory: load_tim_images(&file("st0_pl.tim")?)?,
            items: load_tim_images(&file("itemall.bin")?)?,
        };
        images.validate()?;
        Ok(Self {
            images,
            screen: UiImage::new(SCREEN_WIDTH, SCREEN_HEIGHT),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(build: impl Fn(&mut MenuInput)) -> MenuInput {
        let mut input = MenuInput::default();
        build(&mut input);
        input
    }

    #[test]
    fn main_menu_routes_like_go() {
        let mut flow = MenuFlow::new(GameState::MainMenu);
        assert!(flow.update(MenuInput::default(), 0.016));
        assert!(!flow.update(MenuInput::default(), 0.016));
        flow.update(press(|i| i.action = true), 0.016);
        assert_eq!(flow.state(), GameState::LoadSave);
        flow.update(press(|i| i.action = true), 0.016);
        assert_eq!(flow.state(), GameState::MainMenu);
        flow.update(press(|i| i.down = true), 0.016);
        flow.update(press(|i| i.down = true), 0.016);
        flow.update(press(|i| i.action = true), 0.016);
        assert_eq!(flow.state(), GameState::SpecialMenu);
        flow.update(press(|i| i.action = true), 0.016);
        assert_eq!(flow.state(), GameState::SpecialMenu, "Gallery does nothing");
        flow.update(press(|i| i.down = true), 0.016);
        flow.update(press(|i| i.action = true), 0.016);
        assert_eq!(flow.state(), GameState::MainMenu);
        // The menu cursor was reset to "Load Game"; "New Game" is one down.
        flow.update(press(|i| i.down = true), 0.016);
        flow.update(press(|i| i.action = true), 0.016);
        assert_eq!(flow.state(), GameState::MainGame);
    }

    #[test]
    fn option_entry_does_nothing() {
        let mut flow = MenuFlow::new(GameState::MainMenu);
        for _ in 0..3 {
            flow.update(press(|i| i.down = true), 0.016);
        }
        flow.update(press(|i| i.action = true), 0.016);
        assert_eq!(flow.state(), GameState::MainMenu);
    }

    #[test]
    fn inventory_toggles_and_exits_from_the_exit_tab() {
        let mut flow = MenuFlow::new(GameState::MainGame);
        assert!(!flow.update(MenuInput::default(), 0.016));
        flow.update(press(|i| i.inventory = true), 0.016);
        assert_eq!(flow.state(), GameState::Inventory);
        flow.update(press(|i| i.inventory = true), 0.016);
        assert_eq!(flow.state(), GameState::MainGame);
        flow.update(press(|i| i.inventory = true), 0.016);
        flow.update(press(|i| i.back = true), 0.016);
        assert_eq!(flow.state(), GameState::MainGame);

        flow.update(press(|i| i.inventory = true), 0.016);
        // Up from slot 0 stays; up from slot 1 goes to the reserved slot,
        // then to the tabs; right moves to "Exit".
        flow.update(press(|i| i.right = true), 0.016);
        flow.update(press(|i| i.up = true), 0.016);
        flow.update(press(|i| i.up = true), 0.016);
        flow.update(press(|i| i.right = true), 0.016);
        flow.update(press(|i| i.action = true), 0.016);
        assert_eq!(flow.state(), GameState::MainGame);
    }

    #[test]
    fn inventory_animates_ecg_and_cursor() {
        let mut flow = MenuFlow::new(GameState::Inventory);
        flow.update(MenuInput::default(), 0.0);
        assert!(!flow.update(MenuInput::default(), 0.01));
        assert!(flow.update(MenuInput::default(), 0.03));
    }

    #[test]
    fn finds_files_and_data_dir_ignoring_case() {
        let root = std::env::temp_dir().join(format!("obh2-ui-{}", std::process::id()));
        let data = root.join("Common").join("Data");
        fs::create_dir_all(&data).unwrap();
        fs::write(data.join("TIT_BG.ADT"), b"x").unwrap();
        assert_eq!(common_data_dir(&root), Some(data.clone()));
        // On a case-insensitive file system the exact path already matches.
        let found = find_ignoring_case(&data, "Tit_bg.adt").expect("found ignoring case");
        assert!(found.is_file());
        assert!(found
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.eq_ignore_ascii_case("tit_bg.adt")));
        assert!(find_ignoring_case(&data, "missing.bin").is_none());
        fs::remove_dir_all(&root).ok();
    }
}
