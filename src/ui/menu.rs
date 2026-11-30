//! Menu cursors, migrated from Go `ui/menu.go` (`Menu`) and
//! `ui/inventorymenu.go` (`InventoryMenu`).

use crate::inventory::RESERVED_SLOT;

/// Go `MAX_TOP_MENU_SLOTS` (File, Map, Item, Exit).
pub const TOP_MENU_SLOTS: i32 = 4;
/// Go `MAX_INVENTORY_SLOTS`: the 2×4 item grid.
pub const GRID_SLOTS: i32 = 8;
const RESERVED: i32 = RESERVED_SLOT as i32;

/// Edge-triggered menu buttons for one frame (Go `IsActiveOnce`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MenuInput {
    pub up: bool,
    pub down: bool,
    pub left: bool,
    pub right: bool,
    /// Go `ACTION_BUTTON` (Enter).
    pub action: bool,
    /// Go `PLAYER_VIEW_INVENTORY` (Tab).
    pub inventory: bool,
    /// Controller B / Backspace: leaves the inventory (Rust addition).
    pub back: bool,
}

impl MenuInput {
    pub fn any(&self) -> bool {
        self.up
            || self.down
            || self.left
            || self.right
            || self.action
            || self.inventory
            || self.back
    }
}

/// Go `ui.Menu`: a vertical list clamped at both ends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Menu {
    pub current: i32,
    pub max_options: i32,
    pub selected: bool,
    pub changed: bool,
}

impl Menu {
    pub fn new(max_options: i32) -> Self {
        Self {
            current: 0,
            max_options,
            selected: false,
            changed: false,
        }
    }

    /// Go `HandleMenuEvent`.
    pub fn handle(&mut self, input: MenuInput) {
        self.selected = input.action;
        if input.up {
            self.current = (self.current - 1).max(0);
            self.changed = true;
        } else if input.down {
            self.current = (self.current + 1).min(self.max_options - 1);
            self.changed = true;
        } else {
            self.changed = false;
        }
    }
}

/// Go `ui.InventoryMenu` with its PlayStation-style status fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InventoryMenu {
    function0: i32,
    function1: i32,
    top_cursor: i32,
    main_cursor: i32,
    blink_up: bool,
    blink_timer: i32,
}

impl Default for InventoryMenu {
    fn default() -> Self {
        let mut menu = Self {
            function0: 0,
            function1: 0,
            top_cursor: 0,
            main_cursor: 0,
            blink_up: false,
            blink_timer: 0,
        };
        menu.reset();
        menu
    }
}

impl InventoryMenu {
    /// Go `Reset`: the item grid is open with the cursor on the first slot.
    pub fn reset(&mut self) {
        self.function0 = 3;
        self.function1 = 0;
        self.top_cursor = 2;
        self.main_cursor = 0;
        self.blink_up = false;
        self.blink_timer = 50;
    }

    /// Go `HandleSwitchMenuOption`.
    pub fn handle_navigation(&mut self, input: MenuInput) {
        if self.is_cursor_on_top_menu() {
            if input.left {
                self.top_cursor = (self.top_cursor - 1).max(0);
            } else if input.right {
                self.top_cursor = (self.top_cursor + 1).min(TOP_MENU_SLOTS - 1);
            }
            return;
        }
        if self.is_editing_items() {
            if input.left {
                self.prev_item();
            } else if input.right {
                self.next_item();
            } else if input.up {
                self.prev_row();
            } else if input.down {
                self.next_row();
            }
        }
    }

    fn next_item(&mut self) {
        if self.main_cursor != RESERVED {
            self.main_cursor = (self.main_cursor + 1).min(GRID_SLOTS - 1);
        }
    }

    fn prev_item(&mut self) {
        if self.main_cursor != RESERVED {
            self.main_cursor = (self.main_cursor - 1).max(0);
        }
    }

    fn next_row(&mut self) {
        if self.main_cursor == RESERVED {
            self.main_cursor = 1;
        } else if self.main_cursor + 2 < GRID_SLOTS {
            self.main_cursor += 2;
        }
    }

    /// Go `PrevRowInItemList`: slot 1 goes up to the reserved slot, and the
    /// reserved slot goes up to the top menu.
    fn prev_row(&mut self) {
        if self.main_cursor == RESERVED {
            self.main_cursor = 0;
            self.function0 = 2;
        } else if self.main_cursor >= 2 {
            self.main_cursor -= 2;
        } else if self.main_cursor == 1 {
            self.main_cursor = RESERVED;
        }
    }

    pub fn is_cursor_on_top_menu(&self) -> bool {
        self.function0 < 3
    }

    pub fn is_editing_items(&self) -> bool {
        self.function0 == 3 && self.top_cursor == 2
    }

    pub fn is_top_menu_on_items(&self) -> bool {
        self.function0 < 3 && self.top_cursor == 2
    }

    pub fn is_top_menu_exit(&self) -> bool {
        self.top_cursor == 3
    }

    pub fn open_item_grid(&mut self) {
        self.function0 = 3;
    }

    /// Go `UpdateCursorBlink`: the brightness ramps between 50 and 120.
    pub fn update_blink(&mut self) {
        if self.function1 != 0 {
            self.blink_timer = 60;
        } else if !self.blink_up {
            if self.blink_timer > 120 {
                self.blink_up = true;
            }
            self.blink_timer += 3;
        } else {
            if self.blink_timer < 50 {
                self.blink_up = false;
            }
            self.blink_timer -= 3;
        }
    }

    pub fn blink_brightness(&self) -> f64 {
        f64::from(self.blink_timer) / 128.0
    }

    pub fn is_cursor_on_reserved(&self) -> bool {
        self.main_cursor == RESERVED
    }

    pub fn main_cursor(&self) -> i32 {
        self.main_cursor
    }

    pub fn top_cursor(&self) -> i32 {
        self.top_cursor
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
    fn vertical_menu_clamps_and_reports_selection() {
        let mut menu = Menu::new(4);
        menu.handle(press(|i| i.up = true));
        assert_eq!(menu.current, 0);
        assert!(menu.changed);
        for _ in 0..6 {
            menu.handle(press(|i| i.down = true));
        }
        assert_eq!(menu.current, 3);
        menu.handle(MenuInput::default());
        assert!(!menu.changed && !menu.selected);
        menu.handle(press(|i| i.action = true));
        assert!(menu.selected);
    }

    #[test]
    fn item_grid_walks_rows_reserved_slot_and_top_menu() {
        let mut menu = InventoryMenu::default();
        assert!(menu.is_editing_items());
        menu.handle_navigation(press(|i| i.right = true));
        assert_eq!(menu.main_cursor(), 1);
        menu.handle_navigation(press(|i| i.down = true));
        assert_eq!(menu.main_cursor(), 3);
        for _ in 0..5 {
            menu.handle_navigation(press(|i| i.down = true));
        }
        assert_eq!(menu.main_cursor(), 7);
        for _ in 0..3 {
            menu.handle_navigation(press(|i| i.up = true));
        }
        assert_eq!(menu.main_cursor(), 1);
        menu.handle_navigation(press(|i| i.up = true));
        assert!(menu.is_cursor_on_reserved());
        menu.handle_navigation(press(|i| i.left = true));
        assert!(menu.is_cursor_on_reserved());
        menu.handle_navigation(press(|i| i.up = true));
        assert!(menu.is_cursor_on_top_menu());
        assert!(menu.is_top_menu_on_items());
        menu.handle_navigation(press(|i| i.right = true));
        assert!(menu.is_top_menu_exit());
        menu.handle_navigation(press(|i| i.right = true));
        assert_eq!(menu.top_cursor(), 3);
    }

    #[test]
    fn cursor_blink_ramps_between_go_limits() {
        let mut menu = InventoryMenu::default();
        let mut seen = Vec::new();
        for _ in 0..80 {
            menu.update_blink();
            seen.push(menu.blink_timer);
        }
        assert!(seen.iter().all(|&value| (44..=126).contains(&value)));
        assert!(seen.contains(&122) && seen.iter().any(|&value| value < 52));
    }
}
