//! Room-script virtual machine, migrated from Go `script/script.go`,
//! `scriptthread.go`, `scriptcontrolflow.go`, `scriptcalculator.go`,
//! `scriptevent.go`, `scriptaot.go`, `scriptsprite.go` and the room-load and
//! event-trigger flow of `state/gamestate.go`.

pub mod aot;

use std::collections::{HashMap, HashSet};

use crate::fileio::scd::*;
use crate::world::Player;
use aot::AotManager;

/// Go `ScriptThreads` length.
pub const THREAD_COUNT: usize = 20;
/// Go `SCRIPT_FRAMES_PER_SECOND`.
pub const SCRIPT_FRAMES_PER_SECOND: f64 = 30.0;
/// Go `WORKSET_PLAYER`, `WORKSET_OBJECT`.
const WORKSET_PLAYER: u8 = 1;
const WORKSET_OBJECT: u8 = 4;
/// Instructions one thread may run in one script frame before it is stopped
/// (Go has no limit; a broken script would hang the game).
const MAX_STEPS_PER_RUN: usize = 10_000;
const LEVELS: usize = 4;
const STACK_SIZE: usize = 8;
const LOOP_LEVELS: usize = 4;

/// What the script can change outside the VM.
pub trait ScriptHost {
    fn aot(&mut self) -> &mut AotManager;
    fn player(&mut self) -> &mut Player;
    /// Go `RemoveCollisionEntity` (SCA element index).
    fn disable_collision(&mut self, id: usize);
    /// Go `GameDef.ChangeCamera` (the host clamps it).
    fn change_camera(&mut self, camera: usize);
}

/// Go `INSTRUCTION_*` return values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Flow {
    ConditionFailed,
    Normal,
    ThreadEnd,
}

#[derive(Debug, Clone, Copy, Default)]
struct LoopState {
    counter: i32,
    break_pc: usize,
    level_if_counter: i32,
    stack_value: usize,
}

#[derive(Debug, Clone, Copy, Default)]
struct LevelState {
    if_else_counter: i32,
    loop_level: i32,
    return_address: usize,
    stack: [usize; STACK_SIZE],
    loops: [LoopState; LOOP_LEVELS],
}

/// Go `ScriptThread`.
#[derive(Debug, Clone, Default)]
struct Thread {
    running: bool,
    work_component: u8,
    work_index: u8,
    pc: usize,
    stack_index: i32,
    sub_level: usize,
    levels: [LevelState; LEVELS],
    override_pc: bool,
}

impl Thread {
    /// Go `ScriptThread.Reset`.
    fn reset(&mut self) {
        *self = Thread::default();
        self.levels[0].if_else_counter = -1;
        self.levels[0].loop_level = -1;
    }

    fn level(&mut self) -> &mut LevelState {
        &mut self.levels[self.sub_level]
    }

    fn push(&mut self, position: usize) -> Result<(), String> {
        let index = usize::try_from(self.stack_index)
            .ok()
            .filter(|&index| index < STACK_SIZE)
            .ok_or_else(|| format!("script stack index {} out of range", self.stack_index))?;
        self.level().stack[index] = position;
        self.stack_index += 1;
        Ok(())
    }

    /// Go `PopStackTop` (Go aborts the program on an empty stack).
    fn pop(&mut self) -> Result<usize, String> {
        if self.stack_index <= 0 || self.stack_index as usize > STACK_SIZE {
            return Err(format!(
                "script stack index {} cannot pop",
                self.stack_index
            ));
        }
        self.stack_index -= 1;
        let index = self.stack_index as usize;
        Ok(self.level().stack[index])
    }

    fn loop_state(&mut self) -> Result<&mut LoopState, String> {
        let level = self.level();
        let index = usize::try_from(level.loop_level)
            .ok()
            .filter(|&index| index < LOOP_LEVELS)
            .ok_or_else(|| format!("script loop level {} out of range", level.loop_level))?;
        Ok(&mut level.loops[index])
    }

    /// Enters a new loop level and returns its state.
    fn enter_loop(&mut self) -> Result<&mut LoopState, String> {
        self.level().loop_level += 1;
        self.loop_state()
    }

    /// Go `ShouldTerminate`.
    fn should_terminate(&mut self, flow: Flow) -> bool {
        flow == Flow::ThreadEnd || self.level().if_else_counter < 0
    }

    /// Go `JumpToNextLocationOnStack`: a failed condition leaves its block.
    fn jump_to_next_location_on_stack(&mut self) -> Result<(), String> {
        self.pc = self.pop()?;
        self.level().if_else_counter -= 1;
        Ok(())
    }
}

/// Go `ScriptDef`: threads plus the flag and variable memory, which persist
/// across rooms (only the threads are reset on a room load).
#[derive(Debug, Clone)]
pub struct ScriptVm {
    threads: Vec<Thread>,
    bits: HashMap<(u8, u8), i32>,
    variables: HashMap<u8, i32>,
    /// `ItemPickedIndex` values of items already taken. Their 16-bit range
    /// does not fit the script's (array, bit) flags, so they are kept apart;
    /// like the flags they persist across rooms.
    picked_items: HashSet<u16>,
    frame_seconds: f64,
}

impl Default for ScriptVm {
    fn default() -> Self {
        Self::new()
    }
}

impl ScriptVm {
    pub fn new() -> Self {
        let mut vm = Self {
            threads: vec![Thread::default(); THREAD_COUNT],
            bits: HashMap::new(),
            variables: HashMap::new(),
            picked_items: HashSet::new(),
            frame_seconds: 0.0,
        };
        vm.reset_threads();
        vm
    }

    fn reset_threads(&mut self) {
        for thread in &mut self.threads {
            thread.reset();
        }
    }

    /// Go `InitScript`.
    fn start(&mut self, script: &Script, thread: usize, function: usize) -> bool {
        let Some(start) = script.function_start(function) else {
            return false;
        };
        let thread = &mut self.threads[thread];
        thread.running = true;
        thread.pc = start;
        true
    }

    /// Go `initScriptOnRoomLoad`: runs the init script once (thread 0,
    /// function 0, one pass over the threads like Go's `RunScript(…, 10.0)`),
    /// then prepares the room script on threads 0 (function 0) and 1
    /// (function 1). Go keeps threads the init script left running and later
    /// runs them against the room script; Rust resets them in between.
    pub fn load_room(&mut self, init: &Script, room: &Script, host: &mut dyn ScriptHost) {
        self.reset_threads();
        if self.start(init, 0, 0) {
            self.run_pass(init, host);
        }
        self.reset_threads();
        self.start(room, 0, 0);
        self.start(room, 1, 1);
        self.frame_seconds = 0.0;
    }

    /// Go `RunScript` with the 30 Hz throttle of `shouldRunScriptFrame`. Go
    /// shares one accumulator across its thread loop, so at 60 fps only some
    /// threads run on a given frame; Rust runs every thread once per script
    /// frame.
    pub fn update(&mut self, room: &Script, elapsed_seconds: f64, host: &mut dyn ScriptHost) {
        self.frame_seconds += elapsed_seconds;
        if self.frame_seconds > 1.0 / SCRIPT_FRAMES_PER_SECOND {
            self.frame_seconds = 0.0;
            self.run_pass(room, host);
        }
    }

    /// Go `handleEventTrigger`: `EVT_EXEC` of `event` on `thread`.
    pub fn exec_event(&mut self, room: &Script, thread: u8, event: u8) {
        if let Err(error) = evt_exec(&mut self.threads, None, room, thread, event) {
            eprintln!("Script event {event}: {error}");
        }
    }

    pub fn item_picked(&self, picked_index: u16) -> bool {
        self.picked_items.contains(&picked_index)
    }

    pub fn mark_item_picked(&mut self, picked_index: u16) {
        self.picked_items.insert(picked_index);
    }

    #[cfg(test)]
    pub fn bit(&self, array: u8, bit: u8) -> i32 {
        self.bits.get(&(array, bit)).copied().unwrap_or(0)
    }

    #[cfg(test)]
    pub fn variable(&self, id: u8) -> i32 {
        self.variables.get(&id).copied().unwrap_or(0)
    }

    #[cfg(test)]
    pub fn running_threads(&self) -> usize {
        self.threads.iter().filter(|thread| thread.running).count()
    }

    fn run_pass(&mut self, script: &Script, host: &mut dyn ScriptHost) {
        for index in 0..self.threads.len() {
            if !self.threads[index].running {
                continue;
            }
            if let Err(error) = self.run_thread(index, script, host) {
                eprintln!("Script thread {index} stopped: {error}");
                self.threads[index].running = false;
            }
        }
    }

    /// Go `RunScriptThread`.
    fn run_thread(
        &mut self,
        index: usize,
        script: &Script,
        host: &mut dyn ScriptHost,
    ) -> Result<(), String> {
        let mut steps = 0;
        loop {
            let flow = self.run_until_break(index, script, host, &mut steps)?;
            let thread = &mut self.threads[index];
            if thread.should_terminate(flow) {
                return Ok(());
            }
            thread.jump_to_next_location_on_stack()?;
        }
    }

    /// Go `RunScriptUntilBreakControlFlow`.
    fn run_until_break(
        &mut self,
        index: usize,
        script: &Script,
        host: &mut dyn ScriptHost,
        steps: &mut usize,
    ) -> Result<Flow, String> {
        loop {
            *steps += 1;
            if *steps > MAX_STEPS_PER_RUN {
                return Err(format!(
                    "more than {MAX_STEPS_PER_RUN} instructions in one frame"
                ));
            }
            let pc = self.threads[index].pc;
            let instruction = script
                .instruction(pc)
                .ok_or_else(|| format!("no valid instruction at byte {pc}"))?;
            self.threads[index].override_pc = false;
            let flow = self.execute(index, instruction, script, host)?;
            let thread = &mut self.threads[index];
            if !thread.override_pc {
                thread.pc += instruction.len();
            }
            thread.override_pc = false;
            if flow != Flow::Normal {
                return Ok(flow);
            }
        }
    }

    /// Go `ExecuteSingleInstruction`.
    fn execute(
        &mut self,
        index: usize,
        b: &[u8],
        script: &Script,
        host: &mut dyn ScriptHost,
    ) -> Result<Flow, String> {
        let u16_at = |at: usize| usize::from(u16::from_le_bytes([b[at], b[at + 1]]));
        let i16_at = |at: usize| i32::from(i16::from_le_bytes([b[at], b[at + 1]]));
        let thread = &mut self.threads[index];
        match b[0] {
            OP_EVT_END => {
                // Go `ScriptEvtEnd`: return from a GOSUB or end the thread.
                // Go restores the stack index from the sub-level's if counter
                // (read before leaving it, so usually -1 + 1 = 0), which
                // empties the caller's stack: a GOSUB inside an IF followed by
                // ELSE then pops below zero (ROOM1110). Rust restores it from
                // the caller's level, which owns the stack being resumed.
                if thread.sub_level != 0 {
                    thread.sub_level -= 1;
                    thread.pc = thread.level().return_address;
                    thread.override_pc = true;
                    thread.stack_index = thread.level().if_else_counter + 1;
                    return Ok(Flow::Normal);
                }
                thread.running = false;
                return Ok(Flow::ThreadEnd);
            }
            OP_EVT_EXEC => {
                evt_exec(&mut self.threads, Some(index), script, b[1], b[3])?;
            }
            OP_IF_START => {
                let end = thread.pc + b.len() + u16_at(2);
                thread.level().if_else_counter += 1;
                thread.push(end)?;
            }
            OP_ELSE_START => {
                thread.stack_index -= 1;
                thread.level().if_else_counter -= 1;
                thread.pc += u16_at(2);
                thread.override_pc = true;
            }
            OP_END_IF => {
                thread.stack_index -= 1;
                thread.level().if_else_counter -= 1;
            }
            OP_SLEEP => {
                // The SLEEPING opcode is the SLEEP instruction's second byte.
                thread.pc += 1;
                thread.override_pc = true;
                thread.enter_loop()?.counter = u16_at(2) as i32;
            }
            OP_SLEEPING => {
                let state = thread.loop_state()?;
                state.counter -= 1;
                // Go waits for exactly 0, so SLEEP 0 would never end.
                if state.counter <= 0 {
                    thread.pc += b.len();
                    thread.level().loop_level -= 1;
                }
                thread.override_pc = true;
                return Ok(Flow::ThreadEnd);
            }
            OP_FOR => {
                let block_end = thread.pc + b.len() + u16_at(2);
                let count = u16_at(4) as i32;
                if count != 0 {
                    let body = thread.pc + b.len();
                    let if_counter = thread.level().if_else_counter;
                    let state = thread.enter_loop()?;
                    *state = LoopState {
                        counter: count,
                        break_pc: block_end,
                        level_if_counter: if_counter,
                        stack_value: body,
                    };
                    thread.pc = body;
                } else {
                    thread.pc = block_end;
                }
                thread.override_pc = true;
            }
            OP_FOR_END => {
                let state = thread.loop_state()?;
                state.counter -= 1;
                let (counter, body) = (state.counter, state.stack_value);
                if counter != 0 {
                    thread.pc = body;
                } else {
                    thread.level().loop_level -= 1;
                    thread.pc += b.len();
                }
                thread.override_pc = true;
            }
            OP_SWITCH => {
                let value = self.variables.get(&b[1]).copied().unwrap_or(0);
                let thread = &mut self.threads[index];
                let mut pc = thread.pc + b.len();
                let if_counter = thread.level().if_else_counter;
                let state = thread.enter_loop()?;
                state.break_pc = pc + u16_at(2);
                state.level_if_counter = if_counter;
                loop {
                    let case = script
                        .instruction(pc)
                        .ok_or_else(|| format!("switch reaches no instruction at byte {pc}"))?;
                    match case[0] {
                        OP_CASE => {
                            let case_value = i32::from(u16::from_le_bytes([case[4], case[5]]));
                            if case_value == value {
                                thread.pc = pc + case.len();
                                break;
                            }
                            pc += case.len() + usize::from(u16::from_le_bytes([case[2], case[3]]));
                        }
                        OP_DEFAULT => {
                            thread.pc = pc + case.len();
                            break;
                        }
                        OP_END_SWITCH => {
                            thread.level().loop_level -= 1;
                            thread.pc = pc + case.len();
                            break;
                        }
                        other => return Err(format!("switch has unexpected opcode {other}")),
                    }
                }
                thread.override_pc = true;
            }
            OP_END_SWITCH => thread.level().loop_level -= 1,
            OP_GOSUB => {
                let start = script
                    .function_start(usize::from(b[1]))
                    .ok_or_else(|| format!("GOSUB to missing function {}", b[1]))?;
                if thread.sub_level + 1 >= LEVELS {
                    return Err("GOSUB nested too deep".to_owned());
                }
                thread.level().return_address = thread.pc + b.len();
                let next = &mut thread.levels[thread.sub_level + 1];
                next.if_else_counter = -1;
                next.loop_level = -1;
                thread.stack_index = 0;
                thread.sub_level += 1;
                thread.pc = start;
                thread.override_pc = true;
            }
            OP_BREAK => {
                let state = *thread.loop_state()?;
                thread.pc = state.break_pc;
                thread.override_pc = true;
                let level = thread.level();
                level.if_else_counter = state.level_if_counter;
                level.loop_level -= 1;
            }
            OP_CHECK => {
                let value = self.bits.get(&(b[1], b[2])).copied().unwrap_or(0);
                if value != i32::from(b[3]) {
                    return Ok(Flow::ConditionFailed);
                }
            }
            OP_SET_BIT => {
                let key = (b[1], b[2]);
                match b[3] {
                    0 => {
                        self.bits.insert(key, 0);
                    }
                    1 => {
                        self.bits.insert(key, 1);
                    }
                    7 => {
                        let current = self.bits.get(&key).copied().unwrap_or(0);
                        self.bits.insert(key, current ^ 1);
                    }
                    other => eprintln!("SCRIPT: invalid set bit operation {other}"),
                }
            }
            OP_COMPARE => {
                let left = self.variables.get(&b[2]).copied().unwrap_or(0);
                let right = i16_at(4);
                let pass = match b[3] {
                    0 => left == right,
                    1 => left > right,
                    2 => left >= right,
                    3 => left < right,
                    4 => left <= right,
                    5 => left != right,
                    6 => left & right != 0,
                    _ => true,
                };
                if !pass {
                    return Ok(Flow::ConditionFailed);
                }
            }
            OP_SAVE => {
                self.variables.insert(b[1], i16_at(2));
            }
            OP_COPY => {
                let value = self.variables.get(&b[2]).copied().unwrap_or(0);
                self.variables.insert(b[1], value);
            }
            OP_CALC => {
                let left = self.variables.get(&b[3]).copied().unwrap_or(0);
                self.variables
                    .insert(b[3], calculate(b[2], left, i16_at(4)));
            }
            OP_CALC2 => {
                let left = self.variables.get(&b[2]).copied().unwrap_or(0);
                let right = self.variables.get(&b[3]).copied().unwrap_or(0);
                self.variables.insert(b[2], calculate(b[1], left, right));
            }
            OP_CUT_CHG => host.change_camera(usize::from(b[1])),
            OP_AOT_SET | OP_AOT_SET_4P => host.aot().set_trigger(AotTrigger::decode(b)),
            OP_DOOR_AOT_SET | OP_DOOR_AOT_SET_4P => {
                if b[2] == AOT_DOOR {
                    host.aot().set_door(Door::decode(b));
                } else {
                    eprintln!("Door has incorrect aot type {}", b[2]);
                }
            }
            OP_ITEM_AOT_SET | OP_ITEM_AOT_SET_4P => {
                if b[2] == AOT_ITEM {
                    host.aot().set_item(ItemAot::decode(b));
                } else {
                    eprintln!("Item has incorrect aot type {}", b[2]);
                }
            }
            OP_AOT_RESET => {
                let mut data = [0; 6];
                data.copy_from_slice(&b[4..10]);
                host.aot().reset(b[1], b[2], b[3], data);
            }
            OP_OBJ_MODEL_SET => host.aot().set_object(ObjectModel::decode(b)),
            OP_WORK_SET => {
                thread.work_component = b[1];
                thread.work_index = b[2];
            }
            OP_POS_SET => {
                if thread.work_component == WORKSET_PLAYER {
                    host.player().position = [i16_at(2) as f32, i16_at(4) as f32, i16_at(6) as f32];
                }
            }
            OP_MEMBER_SET => {
                if b[1] == 15 {
                    let degrees = u16_at(2) as f32 / 4096.0 * 360.0;
                    match thread.work_component {
                        WORKSET_PLAYER => host.player().rotation_degrees = degrees,
                        WORKSET_OBJECT => {
                            let object_index = thread.work_index;
                            if let Some(object) = host.aot().object_mut(object_index) {
                                object.rotation_degrees = Some(degrees);
                            }
                        }
                        _ => {}
                    }
                }
            }
            OP_SCA_ID_SET => {
                if u16_at(2) == 0 {
                    host.disable_collision(usize::from(b[1]));
                }
            }
            OP_SCE_ESPR_ON => host.aot().add_sprite(ScriptSprite::decode(b)),
            OP_SCE_EM_SET => host.aot().add_enemy(EnemySet::decode(b)),
            // Go disables GOTO ("Disable due to infinite loop").
            OP_GOTO => {}
            // CASE/DEFAULT are consumed by SWITCH; every other opcode is
            // ignored, as in Go.
            _ => {}
        }
        Ok(Flow::Normal)
    }
}

/// Go `ScriptEvtExec`: starts `event` on `thread` (0xFF or any number past
/// the thread table picks the first idle thread).
fn evt_exec(
    threads: &mut [Thread],
    current: Option<usize>,
    script: &Script,
    thread: u8,
    event: u8,
) -> Result<(), String> {
    let start = script
        .function_start(usize::from(event))
        .ok_or_else(|| format!("EVT_EXEC of missing function {event}"))?;
    let target = if usize::from(thread) < threads.len() {
        usize::from(thread)
    } else {
        threads.iter().position(|t| !t.running).unwrap_or(0)
    };
    let next = &mut threads[target];
    next.reset();
    next.running = true;
    next.pc = start;
    // Go adds the EVT_EXEC size to the caller's counter afterwards, which
    // would skip the first instruction when a thread restarts itself.
    if current == Some(target) {
        next.override_pc = true;
    }
    Ok(())
}

/// Go `ScriptVariableCalculator`. Division by zero and unknown operations
/// leave the value unchanged (Go panics / aborts).
fn calculate(operation: u8, left: i32, right: i32) -> i32 {
    match operation {
        0 => left.wrapping_add(right),
        1 => left.wrapping_sub(right),
        2 => left.wrapping_mul(right),
        3 | 4 if right == 0 => {
            eprintln!("SCRIPT: division by zero");
            left
        }
        3 => left.wrapping_div(right),
        4 => left.wrapping_rem(right),
        5 => left | right,
        6 => left & right,
        7 => left ^ right,
        8 => !left,
        9 => left.wrapping_shl(right.rem_euclid(32) as u32),
        10 | 11 => left.wrapping_shr(right.rem_euclid(32) as u32),
        other => {
            eprintln!("SCRIPT: invalid calculator operation {other}");
            left
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fileio::scd::tests::{door_instruction, script_bytes};

    #[derive(Default)]
    struct FakeHost {
        aot: AotManager,
        player: Player,
        disabled: Vec<usize>,
        camera: Option<usize>,
    }

    impl ScriptHost for FakeHost {
        fn aot(&mut self) -> &mut AotManager {
            &mut self.aot
        }
        fn player(&mut self) -> &mut Player {
            &mut self.player
        }
        fn disable_collision(&mut self, id: usize) {
            self.disabled.push(id);
        }
        fn change_camera(&mut self, camera: usize) {
            self.camera = Some(camera);
        }
    }

    fn script(functions: &[Vec<u8>]) -> Script {
        Script::parse(&script_bytes(functions)).expect("valid script")
    }

    fn if_block(condition: &[u8], body: &[u8]) -> Vec<u8> {
        let length = (condition.len() + body.len()) as u16;
        let mut bytes = vec![OP_IF_START, 0];
        bytes.extend_from_slice(&length.to_le_bytes());
        bytes.extend_from_slice(condition);
        bytes.extend_from_slice(body);
        bytes
    }

    fn run_init(init: Vec<Vec<u8>>) -> (ScriptVm, FakeHost) {
        let mut vm = ScriptVm::new();
        let mut host = FakeHost::default();
        vm.load_room(&script(&init), &Script::default(), &mut host);
        (vm, host)
    }

    #[test]
    fn init_script_sets_doors_and_camera_then_ends() {
        let mut body = door_instruction(0, 0x01);
        body.extend([OP_CUT_CHG, 4, OP_EVT_END]);
        let (vm, host) = run_init(vec![body]);
        assert_eq!(host.aot.doors.len(), 1);
        assert_eq!(host.camera, Some(4));
        assert_eq!(vm.running_threads(), 0);
    }

    #[test]
    fn if_runs_its_body_only_when_the_bit_matches() {
        let set = [OP_SET_BIT, 0, 5, 1];
        let check_one = [OP_CHECK, 0, 5, 1];
        let check_zero = [OP_CHECK, 0, 6, 1];
        let mut body = set.to_vec();
        body.extend(if_block(&check_one, &[OP_CUT_CHG, 2, OP_END_IF]));
        body.extend(if_block(&check_zero, &[OP_CUT_CHG, 7, OP_END_IF]));
        body.push(OP_EVT_END);
        let (vm, host) = run_init(vec![body]);
        assert_eq!(host.camera, Some(2));
        assert_eq!(vm.bit(0, 5), 1);
    }

    #[test]
    fn failed_condition_jumps_past_the_block_and_continues() {
        let mut body = if_block(&[OP_CHECK, 1, 1, 1], &[OP_CUT_CHG, 9, OP_END_IF]);
        body.extend(door_instruction(3, 0x02));
        body.push(OP_EVT_END);
        let (_, host) = run_init(vec![body]);
        assert_eq!(host.camera, None);
        assert_eq!(host.aot.doors.len(), 1);
    }

    #[test]
    fn else_branch_runs_when_the_if_fails() {
        // IF(check fails) { CUT 1 ; ELSE } CUT 2 ; END_IF
        let mut body = vec![OP_IF_START, 0, 10, 0];
        body.extend([OP_CHECK, 0, 1, 1, OP_CUT_CHG, 1]);
        body.extend([OP_ELSE_START, 0, 7, 0, OP_CUT_CHG, 2, OP_END_IF]);
        body.push(OP_EVT_END);
        let (_, host) = run_init(vec![body]);
        assert_eq!(host.camera, Some(2));
    }

    #[test]
    fn variables_compare_and_calculate() {
        let mut body = vec![OP_SAVE, 3];
        body.extend(10_i16.to_le_bytes());
        body.extend([OP_CALC, 0, 0, 3]);
        body.extend(5_i16.to_le_bytes());
        body.extend([OP_COPY, 4, 3]);
        body.extend([OP_CALC2, 2, 4, 3]);
        let mut compare = vec![OP_COMPARE, 0, 4, 0];
        compare.extend(225_i16.to_le_bytes());
        body.extend(if_block(&compare, &[OP_CUT_CHG, 1, OP_END_IF]));
        body.push(OP_EVT_END);
        let (vm, host) = run_init(vec![body]);
        assert_eq!(vm.variable(3), 15);
        assert_eq!(vm.variable(4), 225);
        assert_eq!(host.camera, Some(1));
    }

    #[test]
    fn switch_jumps_to_the_matching_case() {
        let mut body = vec![OP_SAVE, 1];
        body.extend(2_i16.to_le_bytes());
        let mut cases = Vec::new();
        for (value, camera) in [(1_u16, 11_u8), (2, 12)] {
            cases.extend([OP_CASE, 0, 4, 0]);
            cases.extend(value.to_le_bytes());
            cases.extend([OP_CUT_CHG, camera, OP_BREAK, 0]);
        }
        cases.extend([OP_DEFAULT, 0, OP_CUT_CHG, 13, OP_END_SWITCH, 0]);
        body.extend([OP_SWITCH, 1]);
        body.extend((cases.len() as u16).to_le_bytes());
        body.extend(cases);
        body.push(OP_EVT_END);
        let (_, host) = run_init(vec![body]);
        assert_eq!(host.camera, Some(12));
    }

    #[test]
    fn for_loop_repeats_its_body() {
        let mut body = vec![OP_SAVE, 0, 0, 0];
        body.extend([OP_FOR, 0, 8, 0, 3, 0]);
        body.extend([OP_CALC, 0, 0, 0]);
        body.extend(1_i16.to_le_bytes());
        body.extend([OP_FOR_END, 0]);
        body.push(OP_EVT_END);
        let (vm, _) = run_init(vec![body]);
        assert_eq!(vm.variable(0), 3);
    }

    #[test]
    fn gosub_runs_a_function_and_returns() {
        let main = vec![OP_GOSUB, 1, OP_CUT_CHG, 3, OP_EVT_END];
        let sub = vec![OP_SAVE, 9, 7, 0, OP_EVT_END];
        let (vm, host) = run_init(vec![main, sub]);
        assert_eq!(vm.variable(9), 7);
        assert_eq!(host.camera, Some(3));
    }

    #[test]
    fn gosub_inside_if_keeps_the_callers_stack_for_else() {
        // IF(bit 0/1 == 0) { GOSUB 1 ; ELSE } CUT 2 ; then CUT 3 after.
        let mut main = vec![OP_IF_START, 0, 10, 0];
        main.extend([OP_CHECK, 0, 1, 0, OP_GOSUB, 1]);
        main.extend([OP_ELSE_START, 0, 6, 0, OP_CUT_CHG, 2]);
        main.extend([OP_CUT_CHG, 3, OP_EVT_END]);
        let sub = vec![OP_SAVE, 1, 4, 0, OP_EVT_END];
        let (vm, host) = run_init(vec![main, sub]);
        assert_eq!(vm.variable(1), 4);
        assert_eq!(host.camera, Some(3));
    }

    #[test]
    fn sleep_pauses_the_thread_for_its_count_of_script_frames() {
        // Go: SLEEP n counts down once per script frame, and the frame that
        // reaches 0 still ends the thread's turn, so the next instruction runs
        // on frame n + 1.
        let main = vec![OP_SLEEP, OP_SLEEPING, 2, 0, OP_CUT_CHG, 5, OP_EVT_END];
        let mut vm = ScriptVm::new();
        let mut host = FakeHost::default();
        let room = script(&[main.clone(), main]);
        vm.load_room(&Script::default(), &room, &mut host);
        vm.update(&room, 0.05, &mut host);
        vm.update(&room, 0.05, &mut host);
        assert_eq!(host.camera, None);
        vm.update(&room, 0.05, &mut host);
        assert_eq!(host.camera, Some(5));
        assert_eq!(vm.running_threads(), 0);
    }

    #[test]
    fn evt_exec_starts_another_thread_and_events_can_start_one() {
        let main = vec![OP_EVT_EXEC, 5, 0, 1, OP_EVT_END];
        let event = vec![OP_CUT_CHG, 8, OP_EVT_END];
        let (_, host) = run_init(vec![main, event.clone()]);
        assert_eq!(host.camera, Some(8));

        let mut vm = ScriptVm::new();
        let mut host = FakeHost::default();
        let room = script(&[vec![OP_EVT_END], vec![OP_EVT_END], event]);
        vm.load_room(&Script::default(), &room, &mut host);
        vm.exec_event(&room, 0xff, 2);
        vm.update(&room, 0.05, &mut host);
        assert_eq!(host.camera, Some(8));
    }

    #[test]
    fn player_position_rotation_and_collision_come_from_the_script() {
        let mut body = vec![OP_WORK_SET, WORKSET_PLAYER, 0, OP_POS_SET, 0];
        for value in [100_i16, -1800, 300] {
            body.extend(value.to_le_bytes());
        }
        body.extend([OP_MEMBER_SET, 15]);
        body.extend(1024_u16.to_le_bytes());
        body.extend([OP_SCA_ID_SET, 11, 0, 0, OP_SCA_ID_SET, 12, 0, 0xfc]);
        body.push(OP_EVT_END);
        let (_, host) = run_init(vec![body]);
        assert_eq!(host.player.position, [100.0, -1800.0, 300.0]);
        assert_eq!(host.player.rotation_degrees, 90.0);
        assert_eq!(host.disabled, vec![11]);
    }

    #[test]
    fn runaway_and_broken_scripts_stop_their_thread() {
        // FOR 0xffff times over an empty body would take too long; a GOSUB to
        // itself overflows the levels instead. Both must stop cleanly.
        let (vm, _) = run_init(vec![vec![OP_GOSUB, 0, OP_EVT_END]]);
        assert_eq!(vm.running_threads(), 0);
        let (vm, _) = run_init(vec![vec![0xff]]);
        assert_eq!(vm.running_threads(), 0);
    }

    #[test]
    fn flags_persist_across_room_loads() {
        let (mut vm, mut host) = run_init(vec![vec![OP_SET_BIT, 2, 3, 1, OP_EVT_END]]);
        vm.load_room(&script(&[vec![OP_EVT_END]]), &Script::default(), &mut host);
        assert_eq!(vm.bit(2, 3), 1);
    }

    #[test]
    fn calculator_matches_go_and_survives_division_by_zero() {
        assert_eq!(calculate(3, 7, 2), 3);
        assert_eq!(calculate(4, 7, 2), 1);
        assert_eq!(calculate(3, 7, 0), 7);
        assert_eq!(calculate(8, 0, 0), -1);
        assert_eq!(calculate(9, 1, 33), 2);
        assert_eq!(calculate(10, -8, 1), -4);
    }
}
