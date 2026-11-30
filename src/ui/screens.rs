//! Screen layouts, migrated from Go `ui_render/menumain.go`,
//! `ui_render/menusave.go` and `ui_render/menuinventory.go`. Every picture is
//! a region of the user's own `Tit_bg.adt`, `tmojipal.bin`, `type00.adt`,
//! `st0_pl.tim` and `itemall.bin`, copied at the same coordinates as Go.

use super::health::{ecg_line_color, HealthDisplay, HEALTH_FINE};
use super::image::{UiImage, SCREEN_HEIGHT, SCREEN_WIDTH};
use super::menu::InventoryMenu;
use crate::inventory::{Inventory, RESERVED_SLOT};

const SELECTED: f64 = 1.0;
const UNSELECTED: f64 = 0.3;
const FULL_SCREEN: [i32; 4] = [0, 0, SCREEN_WIDTH as i32, SCREEN_HEIGHT as i32];

const ITEMLIST_X: i32 = 220;
const ITEMLIST_Y: i32 = 70;
const HEALTH_X: i32 = 58;
const HEALTH_Y: i32 = 29;
const INVENTORY_BACKGROUND: [u8; 4] = [5, 5, 31, 255];
const DESCRIPTION_BACKGROUND: [u8; 4] = [6, 13, 23, 255];

/// Pictures used by the menus, loaded once.
pub struct MenuImages {
    /// `Common/Data/Tit_bg.adt` (Go `MENU_IMAGE_FILE`).
    pub title_background: UiImage,
    /// `Common/Data/tmojipal.bin` (Go `MENU_TEXT_FILE`).
    pub title_text: Vec<UiImage>,
    /// `Common/Data/type00.adt` (Go `SAVE_SCREEN_FILE`).
    pub save_screen: UiImage,
    /// `Common/Data/st0_pl.tim` (Go `INVENTORY_FILE`).
    pub inventory: Vec<UiImage>,
    /// `Common/Data/itemall.bin` (Go `ITEMALL_FILE`).
    pub items: Vec<UiImage>,
}

impl MenuImages {
    /// Go indexes these lists directly; check the counts once instead of
    /// panicking while drawing.
    pub fn validate(&self) -> Result<(), String> {
        if self.title_text.len() < 3 {
            return Err(format!(
                "tmojipal.bin has {} TIMs; the menus need 3",
                self.title_text.len()
            ));
        }
        if self.inventory.len() < 6 {
            return Err(format!(
                "st0_pl.tim has {} TIMs; the inventory needs 6",
                self.inventory.len()
            ));
        }
        if self.items.len() < 3 {
            return Err(format!(
                "itemall.bin has {} TIMs; the inventory needs 3",
                self.items.len()
            ));
        }
        Ok(())
    }
}

/// Go `buildTitleText`: the logo assembled from four pieces.
fn title_text(screen: &mut UiImage, text: &[UiImage]) {
    screen.write(18, 30, &text[1], [0, 0, 128, 81]);
    screen.write(146, 31, &text[1], [0, 81, 128, 81 + 47]);
    screen.write(146, 78, &text[2], [0, 0, 128, 34]);
    screen.write(274, 31, &text[2], [0, 34, 46, 34 + 82]);
}

/// Go `UpdateMainMenu`: Load Game, New Game, Special, Option.
pub fn main_menu(screen: &mut UiImage, images: &MenuImages, option: i32) {
    screen.clear();
    screen.write(0, 0, &images.title_background, FULL_SCREEN);
    title_text(screen, &images.title_text);
    let text = &images.title_text[0];
    let brightness = |index: i32| {
        if index == option {
            SELECTED
        } else {
            UNSELECTED
        }
    };
    screen.write_brightness(114, 134, text, [70, 29, 70 + 106, 29 + 13], brightness(0));
    screen.write_brightness(95, 154, text, [54, 17, 54 + 147, 17 + 12], brightness(1));
    screen.write_brightness(130, 174, text, [94, 96, 94 + 74, 96 + 14], brightness(2));
    screen.write_brightness(125, 194, text, [88, 43, 88 + 74, 43 + 14], brightness(3));
}

/// Go `UpdateSpecialMenu`: the "Special" title, Gallery and Exit.
pub fn special_menu(screen: &mut UiImage, images: &MenuImages, option: i32) {
    screen.clear();
    screen.write(0, 0, &images.title_background, FULL_SCREEN);
    title_text(screen, &images.title_text);
    let text = &images.title_text[0];
    let brightness = |index: i32| {
        if index == option {
            SELECTED
        } else {
            UNSELECTED
        }
    };
    screen.write_brightness(125, 134, text, [94, 96, 94 + 74, 96 + 14], UNSELECTED);
    screen.write_brightness(120, 154, text, [169, 96, 169 + 75, 96 + 14], brightness(0));
    screen.write_brightness(
        135,
        174,
        text,
        [105, 124, 105 + 45, 124 + 14],
        brightness(1),
    );
}

/// Go `GenerateSaveScreenImage`.
pub fn save_screen(screen: &mut UiImage, images: &MenuImages) {
    screen.clear();
    screen.write(0, 0, &images.save_screen, FULL_SCREEN);
}

/// Go `GenerateInventoryImage` (the timers are advanced by the caller).
pub fn inventory(
    screen: &mut UiImage,
    images: &MenuImages,
    menu: &InventoryMenu,
    health: &HealthDisplay,
    inventory: &Inventory,
) {
    screen.clear();
    inventory_background(screen, &images.inventory, menu, health);
    inventory_items(screen, images, menu, inventory);
}

/// Go `buildItems`: item icons are 40×30 cells, six per row, in itemall.bin
/// picture 0.
fn inventory_items(
    screen: &mut UiImage,
    images: &MenuImages,
    menu: &InventoryMenu,
    inventory: &Inventory,
) {
    let icons = &images.items[0];
    let cell = |id: u16| {
        let id = i32::from(id);
        let (x, y) = ((id % 6) * 40, (id / 6) * 30);
        [x, y, x + 40, y + 30]
    };
    let slots = inventory.slots();
    screen.write(
        ITEMLIST_X + 45,
        ITEMLIST_Y - 35,
        icons,
        cell(slots[RESERVED_SLOT].id),
    );
    for row in 0..4 {
        let y = ITEMLIST_Y + 3 + 30 * row;
        let left = slots[(2 * row) as usize].id;
        let right = slots[(2 * row + 1) as usize].id;
        screen.write(ITEMLIST_X + 5, y, icons, cell(left));
        screen.write(ITEMLIST_X + 45, y, icons, cell(right));
    }
    // Equipped item (Go always shows the same picture).
    screen.write(172, 35, &images.items[2], [40, 90, 40 + 80, 90 + 30]);

    if menu.is_editing_items() {
        let (x, y) = if menu.is_cursor_on_reserved() {
            (ITEMLIST_X + 3 + 40, ITEMLIST_Y + 1 - 38)
        } else {
            (
                ITEMLIST_X + 3 + (menu.main_cursor() % 2) * 40,
                ITEMLIST_Y + 1 + (menu.main_cursor() / 2) * 30,
            )
        };
        screen.write_brightness(
            x,
            y,
            &images.inventory[3],
            [0, 30, 44, 30 + 34],
            menu.blink_brightness(),
        );
    }
}

/// Go `buildBackground`: the 256×256 st0_pl.tim pieces reassembled.
fn inventory_background(
    screen: &mut UiImage,
    parts: &[UiImage],
    menu: &InventoryMenu,
    health: &HealthDisplay,
) {
    screen.fill(
        0,
        0,
        SCREEN_WIDTH as i32,
        SCREEN_HEIGHT as i32,
        INVENTORY_BACKGROUND,
    );
    let frame = &parts[0];

    // Player portrait.
    screen.write(7, 16, frame, [106, 152, 110, 212]);
    screen.write(11, 16, frame, [0, 140, 39, 144]);
    screen.write(49, 16, frame, [109, 152, 113, 212]);
    screen.write(11, 72, frame, [0, 140, 39, 144]);
    screen.write(11, 21, &parts[1], [1, 73, 38, 81]);
    screen.write(11, 31, &parts[1], [0, 85, 38, 127]);
    screen.write(11, 30, frame, [56, 164, 94, 165]);
    for y in [17, 33, 49] {
        screen.write(0, y, frame, [107, 242, 114, 256]);
    }
    screen.write(53, 32, frame, [56, 186, 63, 193]);
    // Go uses HEALTH_POS_X here; kept as is.
    screen.write(53, HEALTH_X + 2, frame, [56, 186, 63, 193]);

    health_ecg(screen, parts, health);

    // Equipped item frame.
    screen.write(161, 29, frame, [50, 211, 61, 250]);
    screen.write(172, 29, frame, [0, 158, 80, 164]);
    screen.write(252, 29, frame, [91, 164, 96, 203]);
    screen.write(172, 65, frame, [0, 155, 80, 158]);
    // Extra item.
    screen.write(260, 29, frame, [0, 211, 50, 252]);

    menu_tabs(screen, parts, menu);

    // Item slots frame.
    screen.write(ITEMLIST_X, ITEMLIST_Y + 3, frame, [114, 92, 119, 212]);
    screen.write(ITEMLIST_X, ITEMLIST_Y, frame, [0, 140, 90, 143]);
    screen.write(ITEMLIST_X + 85, ITEMLIST_Y + 3, frame, [114, 92, 119, 212]);
    screen.write(ITEMLIST_X, ITEMLIST_Y + 123, frame, [0, 140, 90, 144]);

    // Description box.
    screen.fill(13, 174, 201, 49, DESCRIPTION_BACKGROUND);
    screen.write(8, 174, frame, [106, 163, 111, 212]);
    screen.write(8, 170, frame, [0, 147, 83, 151]);
    screen.write(91, 170, frame, [0, 80, 128, 84]);
    screen.write(214, 174, frame, [106, 163, 111, 212]);
    screen.write(8, 223, frame, [0, 147, 83, 151]);
    screen.write(91, 223, frame, [0, 80, 128, 84]);
    screen.write(219, 212, frame, [107, 242, 114, 256]);
    screen.write(226, 215, frame, [56, 178, 91, 185]);
    screen.write(261, 215, frame, [56, 178, 91, 185]);
    screen.write(296, 215, frame, [56, 178, 80, 185]);
}

/// Go `buildMenuTabs`: File, Map, Item, Exit; the active tab is white while
/// the cursor is on the tabs and red once its screen is open.
fn menu_tabs(screen: &mut UiImage, parts: &[UiImage], menu: &InventoryMenu) {
    let selected = if menu.is_cursor_on_top_menu() {
        [1.0, 1.0, 1.0]
    } else {
        [1.0, 0.5, 0.5]
    };
    for (tab, x) in [111, 160, 209, 258].into_iter().enumerate() {
        let tint = if tab as i32 == menu.top_cursor() {
            selected
        } else {
            [0.4; 3]
        };
        let row = tab as i32 * 10;
        screen.write(x, 16, &parts[0], [3, 164, 52, 176]);
        screen.write_tinted(x + 1, 17, &parts[5], [0, row, 47, row + 10], tint);
    }
}

/// Go `buildHealthECG` (Go always shows "fine").
fn health_ecg(screen: &mut UiImage, parts: &[UiImage], health: &HealthDisplay) {
    let status = HEALTH_FINE;
    screen.write(HEALTH_X + 2, HEALTH_Y, &parts[0], [0, 92, 99, 139]);
    for i in 0..8 {
        // Go fills from (129 - i, 68 + i) to x = 159.
        screen.fill(129 - i, 68 + i, 30 + i, 1, INVENTORY_BACKGROUND);
    }
    let view = health.view(status);
    for column in 0..32 {
        let start_x = health.offset_x() - column;
        if !(0..80).contains(&start_x) {
            continue;
        }
        let [line_y, line_height] = view.lines[start_x as usize];
        screen.fill(
            start_x + HEALTH_X + 12,
            line_y + HEALTH_Y + 2,
            1,
            line_height + 1,
            ecg_line_color(view, column),
        );
    }
    let status = status as i32;
    screen.write(
        HEALTH_X + 47,
        HEALTH_Y + 25,
        &parts[4],
        [0, status * 11, 44, (status + 1) * 11],
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blank(width: usize, height: usize, count: usize) -> Vec<UiImage> {
        (0..count).map(|_| UiImage::new(width, height)).collect()
    }

    fn images() -> MenuImages {
        let mut text = blank(256, 256, 3);
        // A red pixel inside the "New Game" label (row 17, column 54).
        text[0].fill(54, 17, 1, 1, [200, 0, 0, 255]);
        MenuImages {
            title_background: UiImage::new(320, 240),
            title_text: text,
            save_screen: UiImage::new(320, 240),
            inventory: blank(256, 256, 6),
            items: blank(240, 300, 3),
        }
    }

    fn pixel(screen: &UiImage, x: usize, y: usize) -> [u8; 4] {
        let index = (y * screen.width() + x) * 4;
        screen.rgba()[index..index + 4].try_into().unwrap()
    }

    #[test]
    fn main_menu_dims_unselected_options() {
        let images = images();
        images.validate().expect("enough pictures");
        let mut screen = UiImage::new(SCREEN_WIDTH, SCREEN_HEIGHT);
        main_menu(&mut screen, &images, 1);
        assert_eq!(pixel(&screen, 95, 154), [200, 0, 0, 255]);
        main_menu(&mut screen, &images, 0);
        assert_eq!(pixel(&screen, 95, 154), [60, 0, 0, 255]);
    }

    #[test]
    fn inventory_draws_background_and_ecg() {
        let images = images();
        let mut screen = UiImage::new(SCREEN_WIDTH, SCREEN_HEIGHT);
        let mut health = HealthDisplay::default();
        for _ in 0..20 {
            health.update(0.03);
        }
        inventory(
            &mut screen,
            &images,
            &InventoryMenu::default(),
            &health,
            &Inventory::new(),
        );
        assert_eq!(pixel(&screen, 0, 0), INVENTORY_BACKGROUND);
        // Offset 20, column 0: x = 20 + 58 + 12, y = 20 + 29 + 2 (Go "fine" line 20).
        assert_eq!(pixel(&screen, 90, 51), [32, 255, 32, 255]);
    }

    #[test]
    fn too_few_pictures_are_reported() {
        let mut images = images();
        images.inventory.truncate(2);
        assert!(images.validate().is_err());
    }
}
