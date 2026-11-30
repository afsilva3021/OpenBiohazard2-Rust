//! Script-placed room objects, migrated from Go `world/aot.go` (`AotManager`)
//! plus the sprite, enemy and object lists Go keeps in its render system.
//!
//! Go keeps doors, items and triggers in separate lists and appends every
//! `*_AOT_SET`, so a room script that sets a slot again grows the list each
//! time. Rust keeps the separate lists but replaces an entry of the same kind
//! with the same slot number. Across kinds the lists stay independent, as in
//! Go: on the local data, treating the slot as shared made room scripts
//! replace doors with triggers (ROOM1010 lost its door to ROOM1020).

use crate::fileio::scd::{
    AotHeader, AotTrigger, Door, EnemySet, ItemAot, ObjectModel, ScriptSprite,
};

/// Object index Go skips when placing a model.
pub const NO_MODEL: u8 = 255;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct AotManager {
    pub doors: Vec<Door>,
    pub items: Vec<ItemAot>,
    pub triggers: Vec<AotTrigger>,
    pub sprites: Vec<ScriptSprite>,
    pub enemies: Vec<EnemySet>,
    pub objects: Vec<ObjectModel>,
}

impl AotManager {
    /// Go `AddDoorAot` / `AddDoorAot4p`.
    pub fn set_door(&mut self, door: Door) {
        self.doors.retain(|existing| existing.aot != door.aot);
        self.doors.push(door);
    }

    /// Go `AddItemAot` / `AddItemAot4p`.
    pub fn set_item(&mut self, item: ItemAot) {
        self.items
            .retain(|existing| existing.header.aot != item.header.aot);
        self.items.push(item);
    }

    /// Go `AddAotTrigger` / `AddAotTrigger4p`.
    pub fn set_trigger(&mut self, trigger: AotTrigger) {
        self.triggers
            .retain(|existing| existing.header.aot != trigger.header.aot);
        self.triggers.push(trigger);
    }

    /// Go `ResetAotTrigger`: changes the kind, type and data of the trigger
    /// in that slot, or creates an empty trigger. Doors and items are not
    /// touched, as in Go.
    pub fn reset(&mut self, aot: u8, id: u8, kind: u8, data: [u8; 6]) {
        if let Some(trigger) = self.triggers.iter_mut().find(|t| t.header.aot == aot) {
            trigger.header.id = id;
            trigger.header.kind = kind;
            trigger.data = data;
            return;
        }
        self.triggers.push(AotTrigger {
            header: AotHeader {
                aot,
                id,
                kind,
                floor: 0,
                super_: 0,
            },
            corners: [[0.0; 2]; 4],
            data,
        });
    }

    /// Go `AddScriptSprite`; a sprite id set again is replaced.
    pub fn add_sprite(&mut self, sprite: ScriptSprite) {
        self.sprites.retain(|existing| existing.id != sprite.id);
        self.sprites.push(sprite);
    }

    /// Go `ScriptSceEmSet` (stored; Go loads `EM%03X.EMD` from it).
    pub fn add_enemy(&mut self, enemy: EnemySet) {
        self.enemies.retain(|existing| existing.aot != enemy.aot);
        self.enemies.push(enemy);
    }

    /// Go `SetItemEntity`, keyed by the object index.
    pub fn set_object(&mut self, object: ObjectModel) {
        self.objects
            .retain(|existing| existing.object_index != object.object_index);
        self.objects.push(object);
    }

    pub fn object_mut(&mut self, index: u8) -> Option<&mut ObjectModel> {
        self.objects
            .iter_mut()
            .find(|object| object.object_index == index)
    }

    /// Go `GetDoorNearPlayer` over several probe points.
    pub fn door_at(&self, points: &[[f32; 3]]) -> Option<&Door> {
        points
            .iter()
            .find_map(|&[x, _, z]| self.doors.iter().find(|door| door.contains(x, z)))
    }

    /// First item whose area holds one of the probe points (same probes as
    /// doors). Go has no item pickup; see `Gameplay::pick_up_item`.
    pub fn item_at(&self, points: &[[f32; 3]]) -> Option<&ItemAot> {
        points.iter().find_map(|&[x, _, z]| {
            self.items
                .iter()
                .find(|item| crate::fileio::scd::quad_contains(&item.corners, x, z))
        })
    }

    /// Removes items already taken (by `ItemPickedIndex`) and the object
    /// models they show (`md1_model_id`, 255 = none).
    pub fn remove_picked_items(&mut self, picked: impl Fn(u16) -> bool) {
        let hidden: Vec<u8> = self
            .items
            .iter()
            .filter(|item| picked(item.picked_index) && item.md1_model_id != NO_MODEL)
            .map(|item| item.md1_model_id)
            .collect();
        self.items.retain(|item| !picked(item.picked_index));
        self.objects
            .retain(|object| !hidden.contains(&object.object_index));
    }

    /// Go `GetAotTriggerNearPlayer`.
    pub fn trigger_at(&self, x: f32, z: f32) -> Option<&AotTrigger> {
        self.triggers.iter().find(|trigger| trigger.contains(x, z))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fileio::scd::tests::door_instruction;
    use crate::fileio::scd::AOT_EVENT;

    fn trigger(aot: u8) -> AotTrigger {
        AotTrigger {
            header: AotHeader {
                aot,
                id: AOT_EVENT,
                kind: 0,
                floor: 0,
                super_: 0,
            },
            corners: [[0.0, 0.0], [0.0, 10.0], [10.0, 10.0], [10.0, 0.0]],
            data: [0; 6],
        }
    }

    #[test]
    fn a_slot_is_replaced_only_within_its_kind() {
        let mut aot = AotManager::default();
        aot.set_door(Door::decode(&door_instruction(2, 1)));
        aot.set_door(Door::decode(&door_instruction(2, 5)));
        assert_eq!(aot.doors.len(), 1);
        assert_eq!(aot.doors[0].room, 5);
        aot.set_trigger(trigger(2));
        assert_eq!(aot.doors.len(), 1);
        assert_eq!(aot.triggers.len(), 1);
    }

    #[test]
    fn reset_updates_a_trigger_or_creates_an_empty_one() {
        let mut aot = AotManager::default();
        aot.set_trigger(trigger(1));
        aot.reset(1, 4, 9, [1, 2, 3, 4, 5, 6]);
        assert_eq!(aot.triggers[0].header.id, 4);
        assert_eq!(aot.triggers[0].data, [1, 2, 3, 4, 5, 6]);

        aot.set_door(Door::decode(&door_instruction(3, 1)));
        aot.reset(3, 0, 0, [0; 6]);
        assert_eq!(aot.doors.len(), 1);
        assert_eq!(aot.triggers.len(), 2);
        let created = aot.triggers.iter().find(|t| t.header.aot == 3).unwrap();
        assert_eq!(created.corners, [[0.0; 2]; 4]);
    }

    #[test]
    fn finds_doors_and_triggers_by_position() {
        let mut aot = AotManager::default();
        aot.set_door(Door::decode(&door_instruction(0, 1)));
        aot.set_trigger(trigger(1));
        assert!(aot.door_at(&[[0.0; 3], [125.0, 0.0, 230.0]]).is_some());
        assert!(aot.door_at(&[[0.0; 3]]).is_none());
        assert_eq!(aot.trigger_at(5.0, 5.0).map(|t| t.header.aot), Some(1));
    }

    fn item(aot: u8, picked_index: u16, model: u8) -> ItemAot {
        ItemAot {
            header: AotHeader {
                aot,
                id: 2,
                kind: 0,
                floor: 0,
                super_: 0,
            },
            corners: [[0.0, 0.0], [0.0, 100.0], [100.0, 100.0], [100.0, 0.0]],
            item_id: 30,
            amount: 1,
            picked_index,
            md1_model_id: model,
            act: 0,
        }
    }

    #[test]
    fn finds_items_by_probe_and_hides_picked_ones_with_their_model() {
        let mut manager = AotManager::default();
        manager.set_item(item(0, 7, 1));
        manager.set_item(item(1, 8, NO_MODEL));
        let object = |index| {
            ObjectModel::decode(&{
                let mut bytes = vec![0_u8; 38];
                bytes[1] = index;
                bytes
            })
        };
        manager.set_object(object(1));
        manager.set_object(object(2));
        assert_eq!(
            manager
                .item_at(&[[500.0, 0.0, 500.0], [50.0, 0.0, 50.0]])
                .map(|i| i.header.aot),
            Some(0)
        );
        assert!(manager.item_at(&[[500.0, 0.0, 500.0]]).is_none());

        manager.remove_picked_items(|index| index == 7);
        assert_eq!(manager.items.len(), 1);
        assert_eq!(manager.items[0].picked_index, 8);
        assert_eq!(manager.objects.len(), 1);
        assert_eq!(manager.objects[0].object_index, 2);
    }
}
