//! Player inventory data, migrated from Go `ui/inventorymanager.go`
//! (`InventoryItem`, `initializeInventoryItems`, `RESERVED_ITEM_SLOT`).
//!
//! Go only builds the starting inventory; it never adds items. Rust adds a
//! minimal pickup: an item already carried gains the amount, otherwise it
//! takes the first empty slot. The reserved slot (Go's lighter slot) is never
//! filled by pickups.

/// Go `RESERVED_ITEM_SLOT`.
pub const RESERVED_SLOT: usize = 10;
/// Go `initializeInventoryItems`: 11 slots.
pub const SLOT_COUNT: usize = 11;

/// Go `InventoryItem`. `id == 0` is an empty slot.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct InventoryItem {
    pub id: u16,
    pub amount: u16,
    pub size: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inventory {
    slots: [InventoryItem; SLOT_COUNT],
}

impl Default for Inventory {
    fn default() -> Self {
        Self::new()
    }
}

impl Inventory {
    /// Go's starting inventory: hand gun (18), knife, lighter in the reserved
    /// slot.
    pub fn new() -> Self {
        let mut slots = [InventoryItem::default(); SLOT_COUNT];
        slots[0] = InventoryItem {
            id: 2,
            amount: 18,
            size: 1,
        };
        slots[1] = InventoryItem {
            id: 1,
            amount: 1,
            size: 0,
        };
        slots[RESERVED_SLOT] = InventoryItem {
            id: 47,
            amount: 1,
            size: 0,
        };
        Self { slots }
    }

    pub fn slots(&self) -> &[InventoryItem; SLOT_COUNT] {
        &self.slots
    }

    pub fn contains(&self, id: u16) -> bool {
        id != 0 && self.slots.iter().any(|slot| slot.id == id)
    }

    /// Adds `amount` of item `id`. Returns the slot used, or `None` when the
    /// item is invalid or every pickup slot is taken.
    pub fn add(&mut self, id: u16, amount: u16) -> Option<usize> {
        if id == 0 {
            return None;
        }
        let pickup_slots = (0..SLOT_COUNT).filter(|&slot| slot != RESERVED_SLOT);
        let carried = pickup_slots.clone().find(|&slot| self.slots[slot].id == id);
        let slot =
            carried.or_else(|| pickup_slots.clone().find(|&slot| self.slots[slot].id == 0))?;
        let entry = &mut self.slots[slot];
        entry.id = id;
        entry.amount = entry.amount.saturating_add(amount.max(1));
        Some(slot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_with_go_inventory() {
        let inventory = Inventory::new();
        assert_eq!(inventory.slots()[0].id, 2);
        assert_eq!(inventory.slots()[0].amount, 18);
        assert_eq!(inventory.slots()[1].id, 1);
        assert_eq!(inventory.slots()[RESERVED_SLOT].id, 47);
        assert!(inventory.contains(47));
        assert!(!inventory.contains(0));
    }

    #[test]
    fn stacks_carried_items_and_fills_empty_slots_except_reserved() {
        let mut inventory = Inventory::new();
        assert_eq!(inventory.add(2, 15), Some(0));
        assert_eq!(inventory.slots()[0].amount, 33);
        assert_eq!(inventory.add(30, 1), Some(2));
        for id in 100..107 {
            assert!(inventory.add(id, 1).is_some());
        }
        // Slots 0..=9 are full; the reserved slot stays the lighter.
        assert_eq!(inventory.add(200, 1), None);
        assert_eq!(inventory.slots()[RESERVED_SLOT].id, 47);
        assert_eq!(inventory.add(0, 1), None);
    }
}
