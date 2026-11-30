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
}
