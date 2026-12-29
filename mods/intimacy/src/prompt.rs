//! Native in-game bottom-right `CUiPrompt` interaction button prompts for Mandy's crib hangout
//! (`"Spend Time With Mandy"` on `INPUT_CONTEXT_Y` and `"Send Mandy Home"` on `INPUT_CONTEXT_X`).
//!
//! Uses the game's exact native `CPromptSystem` (`0x09E2_5800`) + `CUiPrompt` (`0xD00` bytes allocated via
//! `rage::operator new` `0x04F9_7130`), zero external overlays and zero `scrThread` dependency.
//! Input activation is read directly from each prompt's own `CStandardPromptMode` (`[prompt + 0xC40]`),
//! updated every frame by the game's `CPromptSystem` (`0x14042D460` -> `0x14042D5D0` -> `0x14042D670`) from
//! live `CControl` state — so whatever keycap or controller button the Xbox title displays (custom `controls.ini`
//! `F`/`E`/`B`/`MOUSE3`, default keyboard, Xbox, or PlayStation DualSense) works natively.
//! Disjoint unique IDs (`0xBEBE_5201..0xBEBE_5202`) avoid any collision with vanilla prompts or `mod-burglary`.

use std::ffi::CString;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::gamepad;
use crate::keybinds::PadBind;
use crate::math::joaat32 as joaat;
use crate::rva::{BASE, check_bytes, detect_external_detour_kind, is_valid_ptr, mission_flag, rd};

// Verified game_scarlett_master.exe (1.0.2.1) CUiPrompt RVAs & prologues (live-proven in `mod-burglary`).
const RVA_PROMPT_SYSTEM_PTR: usize = 0x09E2_5800;
const RVA_CONTROL_HASH_MAP: usize = 0x0AB7_7B90;

const RVA_RAGE_ALLOC: usize = 0x04F9_7130;
const ENTRY_RAGE_ALLOC: &[u8] = &[0xBA, 0x10, 0x00, 0x00, 0x00, 0xE9, 0x36, 0x50, 0xE0, 0xFF];

const RVA_UIPROMPT_PARAMS_CTOR: usize = 0x05A7_4910;
const ENTRY_UIPROMPT_PARAMS_CTOR: &[u8] = &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x31, 0xFF, 0x48, 0xC7];

const RVA_UIPROMPT_CTOR: usize = 0x0050_ADA0;
const ENTRY_UIPROMPT_CTOR: &[u8] = &[0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x28, 0x48];

const RVA_UIPROMPT_SET_FLAG: usize = 0x0050_8870;
const ENTRY_UIPROMPT_SET_FLAG: &[u8] = &[0x41, 0x89, 0xD1, 0x41, 0xC1, 0xE9, 0x06, 0x4A, 0x8B, 0x84];

const RVA_UIPROMPT_SET_ENABLED: usize = 0x0050_88F0;
const ENTRY_UIPROMPT_SET_ENABLED: &[u8] = &[0xF6, 0x81, 0xC2, 0x00, 0x00, 0x00, 0x20, 0x75, 0x09, 0x48];

const RVA_UIPROMPT_SET_ID: usize = 0x0050_8DB0;
const ENTRY_UIPROMPT_SET_ID: &[u8] = &[0x48, 0x39, 0x91, 0xD0, 0x0B, 0x00, 0x00, 0x75, 0x01, 0xC3];

const RVA_UIPROMPT_ADD_CONTROL: usize = 0x0050_8D50;
const ENTRY_UIPROMPT_ADD_CONTROL: &[u8] = &[0xF6, 0x81, 0x7C, 0x0C, 0x00, 0x00, 0x08, 0x75, 0x09, 0x48];

const RVA_UIPROMPT_SET_STD_MODE: usize = 0x056C_6780;
const ENTRY_UIPROMPT_SET_STD_MODE: &[u8] = &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x48, 0x89, 0xCE, 0xB9];

const RVA_UIPROMPT_SET_TEXT_CSTR: usize = 0x056C_6710;
const ENTRY_UIPROMPT_SET_TEXT_CSTR: &[u8] = &[0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x28, 0x48];

const RVA_UIPROMPT_AFTER_SET_TEXT: usize = 0x0050_AC40;
const ENTRY_UIPROMPT_AFTER_SET_TEXT: &[u8] = &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x8D, 0x99];

const RVA_UIPROMPT_REGISTER: usize = 0x0050_A080;
const ENTRY_UIPROMPT_REGISTER: &[u8] = &[0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53];

const RVA_CONTROL_HASH_TO_INPUT: usize = 0x00B1_B050;
const ENTRY_CONTROL_HASH_TO_INPUT: &[u8] = &[0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x28, 0x48];

const PRIMARY_Y_HASHES: &[(&str, u32)] = &[
    ("INPUT_CONTEXT_Y", 0xD51B_784F),
    ("INPUT_PICKUP", 0xE636_0A8E),
    ("INPUT_ENTER", 0xCEFD_9220),
    ("INPUT_FRONTEND_Y", 0x7C01_62C0),
];

const SECONDARY_X_HASHES: &[(&str, u32)] = &[
    ("INPUT_CONTEXT_X", 0xE3BF_959B),
    ("INPUT_JUMP", 0xD9D0_E1C0),
    ("INPUT_RELOAD", 0xE30C_D707),
    ("INPUT_FRONTEND_X", 0x6DB8_C62F),
];

/// Active inside the game's `PHONE` input context on Xbox (`A`), DualSense (`Cross`), and KB+M (`Enter`/`Click`).
const PHONE_ACCEPT_HASHES: &[(&str, u32)] = &[
    ("INPUT_CELLPHONE_SELECT", 0xDC26_4018),
    ("INPUT_FRONTEND_ACCEPT", 0xC7B5_340A),
    ("INPUT_FRONTEND_Y", 0x7C01_62C0),
];

/// Non-exit secondary button for inside-car Backseat prompt (`B` / `Circle` on controller),
/// keeping `Y` / `Triangle` 100% free to enter and exit vehicles cleanly.
const CAR_SECONDARY_B_HASHES: &[(&str, u32)] = &[
    ("INPUT_CONTEXT_B", 0x3B24_C470),
    ("INPUT_CONTEXT_A", 0x5181_713D),
    ("INPUT_VEH_CIN_CAM", 0xD3D7_6761),
    ("INPUT_FRONTEND_B", 0xECE6_C475),
];

const PROMPT_ID_SPEND_TIME: u64 = 0x0000_0000_BEBE_5201;
const PROMPT_ID_SEND_HOME: u64 = 0x0000_0000_BEBE_5202;
const PROMPT_ID_PHONE_BOOK: u64 = 0x0000_0000_BEBE_5203;
const PROMPT_ID_FURNITURE: u64 = 0x0000_0000_BEBE_5204;
const PROMPT_ID_CAR_PRIMARY: u64 = 0x0000_0000_BEBE_5205;
const PROMPT_ID_CAR_SECONDARY: u64 = 0x0000_0000_BEBE_5206;
const PROMPT_ID_ESCORT_PRIMARY: u64 = 0x0000_0000_BEBE_5207;
const PROMPT_ID_ESCORT_SECONDARY: u64 = 0x0000_0000_BEBE_5208;
const PROMPT_ID_ESCORT_CANCEL: u64 = 0x0000_0000_BEBE_5209;
const PROMPT_ID_FLIRT: u64 = 0x0000_0000_BEBE_520A;
/// Fork: scene controls. Never polled.
/// Fork: the rows on whoever the player focuses.
const PROMPT_ID_FOCUS: [u64; 3] = [0x0000_0000_BEBE_520E, 0x0000_0000_BEBE_5210, 0x0000_0000_BEBE_520F];
/// Fork: the rows inside a parked car: two seats, then two ways and "Back".
const PROMPT_ID_CAR_ROWS: [u64; 5] = [0xBEBE_5211, 0xBEBE_5212, 0xBEBE_5213, 0xBEBE_5214, 0xBEBE_5215];
const PROMPT_ID_SCENE: [u64; 3] = [0x0000_0000_BEBE_520B, 0x0000_0000_BEBE_520C, 0x0000_0000_BEBE_520D];

/// Fork: "Remove" in Strangers.
const PROMPT_ID_REMOVE: u64 = 0x0000_0000_BEBE_5216;
/// Fork: the answers of a talk (`talk_ui.rs`), top to bottom: with the keyboard's icons, then with the controller's.
const PROMPT_ID_TALK: [u64; 6] = [0xBEBE_5217, 0xBEBE_5218, 0xBEBE_5219, 0xBEBE_521A, 0xBEBE_521B, 0xBEBE_521C];
/// Fork: "Twerk", with nobody else's option on that key (`twerk_row.rs`).
const PROMPT_ID_TWERK: u64 = 0xBEBE_521D;
/// Fork: "Move" while she dances (`move_row.rs`).
const PROMPT_ID_MOVE: u64 = 0xBEBE_521E;
/// Fork: "Hide" below the options inside a car (`car_hide.rs`).
const PROMPT_ID_HIDE: u64 = 0xBEBE_521F;
/// Fork: "Dance on Pole" while she holds the aim control next to one (`pole_row.rs`).
const PROMPT_ID_POLE: u64 = 0xBEBE_5220;
/// Written over the game's reason when a row is asked for. The game puts its own there when it has decided.
const WHY_NOT_SAID: u8 = 0xFE;

const UIPROMPT_SIZE: usize = 0xD00;
/// `CUiPrompt::m_controls` (`ControlEntry[4]` at `+0x30..+0x3F`, `count: i32` at `+0x40`),
/// verified directly in `CUiPrompt::AddControl` (`0x140508D50` -> `0x140508EF0`).
const UIPROMPT_CONTROLS_OFF: usize = 0x30;
const UIPROMPT_CONTROL_COUNT_OFF: usize = 0x40;
const UIPROMPT_TEXT_OFF: usize = 0xB50;
const UIPROMPT_DIRTY_OFF: usize = 0x124;
/// `CUiPrompt::m_sortOrder` (`i32`), cached by `FillHudData` (`0x14047E55C`); set to `0x7FFF_FFFF` to force recompute.
const UIPROMPT_SORT_ORDER_CACHE_OFF: usize = 0xBF8;
/// Fork: `f32`, what the game compares when two prompts want the same physical button (`0x006F_A050`): the lower one is
/// not drawn, for reason 3. The game works it out (`0x006F_A110`) except for prompts with `TYPE_NO_CONTROL_CHECK`, which
/// keep what is written here, 0 at first: a row with that type loses to anything on its button.
const UIPROMPT_SCORE_OFF: usize = 0x58;
const SCORE_FIRST: f32 = 1.0e6;
/// The prompts the game knows: `[usize]` and `u16`.
const PROMPT_SYSTEM_LIST_OFF: usize = 0x118;
const PROMPT_SYSTEM_COUNT_OFF: usize = 0x120;
/// The mode that `UI_PROMPT_SET_HOLD_MODE` gives a prompt: it fills the ring round the key while that is down.
const VT_HOLD_MODE: usize = 0x061A_5200;
const HOLD_MODE_SINCE_OFF: usize = 0x30;
const HOLD_MODE_MS_OFF: usize = 0x38;
const HOLD_MODE_STATE_OFF: usize = 0x50;
/// `CUiPrompt::m_explicitSortOrder` (`i32`), read by `FillHudData` (`0x14047E651`) when `[prompt + 0xC04] == 1`.
const UIPROMPT_EXPLICIT_ORDER_OFF: usize = 0xC00;
/// `CUiPrompt::m_useExplicitSortOrder` (`u8`), checked (`== 1`) by `FillHudData` (`0x14047E5FC`).
const UIPROMPT_USE_EXPLICIT_ORDER_OFF: usize = 0xC04;
/// `CUiPrompt::m_mode` (`CStandardPromptMode*`), stored by `CUiPrompt::SetMode` (`0x14050AD72`).
const UIPROMPT_MODE_OFF: usize = 0xC40;
/// `CUiPrompt::m_controlSlotMask` (`u16`), written as `1 << slot_idx` by `CUiPrompt::SetSlot` (`0x140509FB0`)
/// and read by `CPromptSystem::GetControlSlot` (`0x1406F9FE6`) when `FLAG_ALLOW_CONCURRENT_MODES` (bit 13) is set:
/// `1` -> `stack_70[0]` and `2` -> `stack_70[1]` coexist in `ResolveControlBucket` (`0x1406FA844..0x1406FA871`)
/// while cleanly evicting exclusive vanilla prompts in `stack_70[2..3]`.
const UIPROMPT_CONTROL_SLOT_MASK_OFF: usize = 0xC7A;
/// `CUiPrompt::m_runtimeFlags` (`u8`), bit `0x02` triggers `CPromptSystem::BeginFrame` (`0x14097C340` -> `0x1456E1B90`)
/// to rebuild all control buckets cleanly after live control updates.
const UIPROMPT_RUNTIME_FLAGS_OFF: usize = 0xC7C;
const UIPROMPT_RUNTIME_FLAG_DIRTY_BUCKETS: u8 = 0x02;
const SORT_ORDER_UNSET: i32 = 0x7FFF_FFFF;
/// `CStandardPromptMode::m_controlBits` (`u8`, bit 0 = control 0 pressed in `CControl`, set by `0x14042D744`).
const STD_MODE_PRESSED_BITS_OFF: usize = 0x10;
/// `CStandardPromptMode::m_progress` (`f32`, set to `1.0` on press by `0x14042D5B2`).
const STD_MODE_PROGRESS_OFF: usize = 0x14;
const FLAG_VISIBLE: u32 = 0;
const FLAG_SCRIPT: u32 = 1;
/// Native in-game `CUiPrompt` flag bit 13 (`1ULL << 13 = 0x2000`, `0xC1 & 0x20`), verified in
/// `CPromptSystem::AddCandidate -> 0x1406F9EE0` (`0x1406F9F0B`) & `ResolveControlBucket` (`0x1406FA844..0x1406FA871`):
/// routes the prompt through `GetControlSlot` (`[prompt + 0xC7A]`) so slot `1` and slot `2` coexist natively
/// in the same physical-button bucket while still competing against and evicting conflicting vanilla prompts.
const FLAG_ALLOW_CONCURRENT_MODES: u32 = 13;
const FLAG_IGNORE_DISABLED_CONTROL: u32 = 61;
/// Fork: "Send Home" is drawn as it is, so it gets no type until the game says that its control is off.
const FOCUS_TYPES: [&[u32]; 3] = [&[TYPE_NO_CONTROL_CHECK], &[TYPE_NO_CONTROL_CHECK], &[]];
/// Looks in a row without being drawn before `TYPE_ALWAYS`.
const LOOKS_BEFORE_ALWAYS: u8 = 4;
/// Fork: the game hides other prompts while the player is locked on to somebody.
const FLAGS_LOCK_ON: [u32; 3] = [14, 17, 18];
/// Fork: the 64 flags, and why the game does not draw the prompt (0: it does).
const UIPROMPT_FLAGS_OFF: usize = 0xC0;
const UIPROMPT_HIDDEN_WHY_OFF: usize = 0xBD8;
/// Fork: one bit per type, what `_UI_PROMPT_SET_TYPE` sets. The game reads it each time it decides on a prompt.
const UIPROMPT_TYPES_OFF: usize = 0xC60;
/// Drawn although its control is not in use now. Nothing else is skipped.
const TYPE_NO_CONTROL_CHECK: u32 = 17;
/// Drawn whatever the game thinks of it, so only on screen while this mod is sure of the moment.
const TYPE_ALWAYS: u32 = 18;

#[repr(C, align(16))]
struct AlignedPromptParams {
    bytes: [u8; 0xC0],
}

#[inline]
fn effective_crib_pad(slot_idx: usize, bind: PadBind) -> PadBind {
    if bind == PadBind::NONE {
        PadBind::single(if slot_idx == 0 { gamepad::BTN_Y } else { gamepad::BTN_X })
    } else {
        bind
    }
}

/// True when the two simultaneous crib prompts share at least one physical controller button
/// (e.g. `LB+Y` + `LB+X` sharing `LB`, or `LT+Y` + `Y` sharing `Y`), requiring the game's native
/// 2-slot bucket coexistence (`FLAG_ALLOW_CONCURRENT_MODES` bit 13 + `CUiPrompt+0xC7A` = `1`/`2`)
/// so `ResolveControlBucket` renders both full multi-button prompts together while evicting vanilla conflicts.
#[inline]
pub fn slots_share_physical_button(primary: PadBind, secondary: PadBind) -> bool {
    let eff0 = effective_crib_pad(0, primary);
    let eff1 = effective_crib_pad(1, secondary);
    ((eff0.modifier | eff0.button) & (eff1.modifier | eff1.button)) != 0
}

/// Native `CUiPrompt+0xC7A` control slot bitmask (`1` -> `stack_70[0]`, `2` -> `stack_70[1]`, `0` -> exclusive).
#[inline]
fn control_slot_mask(slot_idx: usize, allow_shared: bool) -> u16 {
    if allow_shared && slot_idx < 2 {
        1u16 << slot_idx
    } else {
        0
    }
}

#[derive(Default)]
struct PromptSlot {
    ptr: usize,
    visible: bool,
    prev_pressed: bool,
    /// Requires observing the bound control released at least once after becoming visible so holding
    /// `F`/`Y` to exit a vehicle near Mandy never accidentally fires the prompt on frame 1.
    armed_release: bool,
    /// In English, as it was asked for.
    last_text: String,
    /// Fork: `lang::stamp` when the game was given it.
    last_lang: u32,
    last_pad_bind: Option<PadBind>,
    /// Whether the game's native 2-slot coexistence (`FLAG_ALLOW_CONCURRENT_MODES` bit 13 + `0xC7A`) is active.
    shared_control: bool,
    /// Number of active controls currently written at `[ptr + 0x30]` (`1` or `2`).
    ctrl_count: u8,
    /// True when `[ptr + 0x30]` enforces the player's full `PadBind`.
    pad_matched: bool,
    /// Fork: only drawn as `TYPE_ALWAYS`. It has that type while it is on screen, and never otherwise.
    always: bool,
    /// Fork: what has been done so that it wins its button: 0 nothing, 1 it goes first, 2 with the other control of the
    /// same key too, 3 nothing helped.
    first: u8,
    /// Written down who had the button.
    won: bool,
    /// The game fills the ring round its key.
    ring: bool,
}

struct PromptManager {
    init_attempted: bool,
    prologues_ok: bool,
    slots: [PromptSlot; 10],
    /// Fork: made the first time the scene controls are shown, so with that switch off nothing is added.
    scene_created: bool,
    scene: [PromptSlot; 3],
    focus: [PromptSlot; 3],
    /// Fork: like `scene`, only made when they are first wanted.
    car: [PromptSlot; 5],
    /// Fork: the same.
    remove: PromptSlot,
    /// Fork: the same.
    talk: [PromptSlot; 6],
    /// Fork: the same.
    twerk: PromptSlot,
    pole: PromptSlot,
    /// Fork: the same.
    moves: PromptSlot,
    /// Fork: the same.
    hide: PromptSlot,
}

impl PromptManager {
    const fn new() -> Self {
        const SCENE_SLOT: PromptSlot = PromptSlot {
            ptr: 0,
            visible: false,
            prev_pressed: false,
            armed_release: false,
            last_text: String::new(),
            last_lang: 0,
            last_pad_bind: None,
            shared_control: false,
            ctrl_count: 1,
            pad_matched: true,
            always: false,
            first: 0,
            won: false,
            ring: false,
        };
        Self {
            scene_created: false,
            scene: [SCENE_SLOT; 3],
            focus: [SCENE_SLOT; 3],
            car: [SCENE_SLOT; 5],
            remove: SCENE_SLOT,
            talk: [SCENE_SLOT; 6],
            twerk: SCENE_SLOT,
            pole: SCENE_SLOT,
            moves: SCENE_SLOT,
            hide: SCENE_SLOT,
            init_attempted: false,
            prologues_ok: false,
            slots: [
                PromptSlot {
                    ptr: 0,
                    visible: false,
                    prev_pressed: false,
                    armed_release: false,
                    last_text: String::new(),
                    last_lang: 0,
                    last_pad_bind: None,
                    shared_control: false,
                    ctrl_count: 1,
                    pad_matched: true,
                    always: false,
                    first: 0,
                    won: false,
                    ring: false,
                },
                PromptSlot {
                    ptr: 0,
                    visible: false,
                    prev_pressed: false,
                    armed_release: false,
                    last_text: String::new(),
                    last_lang: 0,
                    last_pad_bind: None,
                    shared_control: false,
                    ctrl_count: 1,
                    pad_matched: true,
                    always: false,
                    first: 0,
                    won: false,
                    ring: false,
                },
                PromptSlot {
                    ptr: 0,
                    visible: false,
                    prev_pressed: false,
                    armed_release: false,
                    last_text: String::new(),
                    last_lang: 0,
                    last_pad_bind: None,
                    shared_control: false,
                    ctrl_count: 1,
                    pad_matched: true,
                    always: false,
                    first: 0,
                    won: false,
                    ring: false,
                },
                PromptSlot {
                    ptr: 0,
                    visible: false,
                    prev_pressed: false,
                    armed_release: false,
                    last_text: String::new(),
                    last_lang: 0,
                    last_pad_bind: None,
                    shared_control: false,
                    ctrl_count: 1,
                    pad_matched: true,
                    always: false,
                    first: 0,
                    won: false,
                    ring: false,
                },
                PromptSlot {
                    ptr: 0,
                    visible: false,
                    prev_pressed: false,
                    armed_release: false,
                    last_text: String::new(),
                    last_lang: 0,
                    last_pad_bind: None,
                    shared_control: false,
                    ctrl_count: 1,
                    pad_matched: true,
                    always: false,
                    first: 0,
                    won: false,
                    ring: false,
                },
                PromptSlot {
                    ptr: 0,
                    visible: false,
                    prev_pressed: false,
                    armed_release: false,
                    last_text: String::new(),
                    last_lang: 0,
                    last_pad_bind: None,
                    shared_control: false,
                    ctrl_count: 1,
                    pad_matched: true,
                    always: false,
                    first: 0,
                    won: false,
                    ring: false,
                },
                PromptSlot {
                    ptr: 0,
                    visible: false,
                    prev_pressed: false,
                    armed_release: false,
                    last_text: String::new(),
                    last_lang: 0,
                    last_pad_bind: None,
                    shared_control: false,
                    ctrl_count: 1,
                    pad_matched: true,
                    always: false,
                    first: 0,
                    won: false,
                    ring: false,
                },
                PromptSlot {
                    ptr: 0,
                    visible: false,
                    prev_pressed: false,
                    armed_release: false,
                    last_text: String::new(),
                    last_lang: 0,
                    last_pad_bind: None,
                    shared_control: false,
                    ctrl_count: 1,
                    pad_matched: true,
                    always: false,
                    first: 0,
                    won: false,
                    ring: false,
                },
                PromptSlot {
                    ptr: 0,
                    visible: false,
                    prev_pressed: false,
                    armed_release: false,
                    last_text: String::new(),
                    last_lang: 0,
                    last_pad_bind: None,
                    shared_control: false,
                    ctrl_count: 1,
                    pad_matched: true,
                    always: false,
                    first: 0,
                    won: false,
                    ring: false,
                },
                PromptSlot {
                    ptr: 0,
                    visible: false,
                    prev_pressed: false,
                    armed_release: false,
                    last_text: String::new(),
                    last_lang: 0,
                    last_pad_bind: None,
                    shared_control: false,
                    ctrl_count: 1,
                    pad_matched: true,
                    always: false,
                    first: 0,
                    won: false,
                    ring: false,
                },
            ],
        }
    }
}

static PROMPTS: Mutex<PromptManager> = Mutex::new(PromptManager::new());
static READY: AtomicBool = AtomicBool::new(false);

fn verify_prompt_prologues(base: usize) -> bool {
    let checks: &[(&str, usize, &[u8])] = &[
        ("RAGE_ALLOC", RVA_RAGE_ALLOC, ENTRY_RAGE_ALLOC),
        ("UIPROMPT_PARAMS_CTOR", RVA_UIPROMPT_PARAMS_CTOR, ENTRY_UIPROMPT_PARAMS_CTOR),
        ("UIPROMPT_CTOR", RVA_UIPROMPT_CTOR, ENTRY_UIPROMPT_CTOR),
        ("UIPROMPT_SET_FLAG", RVA_UIPROMPT_SET_FLAG, ENTRY_UIPROMPT_SET_FLAG),
        ("UIPROMPT_SET_ENABLED", RVA_UIPROMPT_SET_ENABLED, ENTRY_UIPROMPT_SET_ENABLED),
        ("UIPROMPT_SET_ID", RVA_UIPROMPT_SET_ID, ENTRY_UIPROMPT_SET_ID),
        ("UIPROMPT_ADD_CONTROL", RVA_UIPROMPT_ADD_CONTROL, ENTRY_UIPROMPT_ADD_CONTROL),
        ("UIPROMPT_SET_STD_MODE", RVA_UIPROMPT_SET_STD_MODE, ENTRY_UIPROMPT_SET_STD_MODE),
        ("UIPROMPT_SET_TEXT_CSTR", RVA_UIPROMPT_SET_TEXT_CSTR, ENTRY_UIPROMPT_SET_TEXT_CSTR),
        ("UIPROMPT_AFTER_SET_TEXT", RVA_UIPROMPT_AFTER_SET_TEXT, ENTRY_UIPROMPT_AFTER_SET_TEXT),
        ("UIPROMPT_REGISTER", RVA_UIPROMPT_REGISTER, ENTRY_UIPROMPT_REGISTER),
        ("CONTROL_HASH_TO_INPUT", RVA_CONTROL_HASH_TO_INPUT, ENTRY_CONTROL_HASH_TO_INPUT),
    ];
    let mut ok = true;
    for &(name, rva, expected) in checks {
        let addr = base + rva;
        if check_bytes(addr, expected) {
            continue;
        }
        if let Some((kind, dest)) = detect_external_detour_kind(addr) {
            tracing::info!("intimacy::prompt: {name} (+{rva:#x}) externally detoured ({kind} -> {dest:#x}); accepting");
            continue;
        }
        tracing::error!("intimacy::prompt: prologue mismatch at {name} (+{rva:#x})");
        ok = false;
    }
    ok
}

fn get_prompt_system(base: usize) -> Option<usize> {
    let sys = unsafe { rd::<usize>(base + RVA_PROMPT_SYSTEM_PTR)? };
    if !is_valid_ptr(sys) {
        return None;
    }
    let active = unsafe { rd::<u8>(sys + 0xE8)? };
    (active == 1).then_some(sys)
}

unsafe fn resolve_control_input(base: usize, candidates: &[(&'static str, u32)]) -> Option<(&'static str, u16, u8)> {
    let lookup: unsafe extern "win64" fn(usize, *mut [u8; 4], u32) =
        unsafe { std::mem::transmute(base + RVA_CONTROL_HASH_TO_INPUT) };
    let map_ptr = base + RVA_CONTROL_HASH_MAP;
    for &(name, hash) in candidates {
        let mut out = [0u8; 4];
        unsafe { lookup(map_ptr, &mut out, hash) };
        let input_id = u16::from_le_bytes([out[0], out[1]]);
        let input_flag = out[2];
        if input_id != 0 && input_flag != 0 {
            return Some((name, input_id, input_flag));
        }
    }
    None
}

unsafe fn set_prompt_flag(base: usize, prompt: usize, flag_idx: u32, val: bool) {
    let f: unsafe extern "win64" fn(usize, u32, u8) =
        unsafe { std::mem::transmute(base + RVA_UIPROMPT_SET_FLAG) };
    unsafe { f(prompt, flag_idx, u8::from(val)) };
}

unsafe fn set_prompt_enabled(base: usize, prompt: usize, enabled: bool) {
    let f: unsafe extern "win64" fn(usize, u8) =
        unsafe { std::mem::transmute(base + RVA_UIPROMPT_SET_ENABLED) };
    unsafe { f(prompt, u8::from(enabled)) };
}

unsafe fn set_prompt_text_cstr(base: usize, prompt: usize, text: &str) {
    // Fork: the only way out for the texts of the prompts.
    let text = crate::lang::text(crate::lang::Way::Prompt, text);
    let Ok(cs) = CString::new(text.replace('\0', "")) else { return };
    let set_cstr: unsafe extern "win64" fn(usize, *const i8) -> u8 =
        unsafe { std::mem::transmute(base + RVA_UIPROMPT_SET_TEXT_CSTR) };
    let after: unsafe extern "win64" fn(usize, usize) =
        unsafe { std::mem::transmute(base + RVA_UIPROMPT_AFTER_SET_TEXT) };
    let changed = unsafe { set_cstr(prompt + UIPROMPT_TEXT_OFF, cs.as_ptr()) };
    if changed != 0 {
        unsafe {
            let dirty = (prompt + UIPROMPT_DIRTY_OFF) as *mut u8;
            *dirty |= 2;
        }
    }
    unsafe { after(prompt, 0) };
}

unsafe fn create_and_register_slot(
    base: usize,
    sys: usize,
    unique_id: u64,
    candidates: &[(&'static str, u32)],
    initial_label: &str,
    explicit_sort_order: Option<i32>,
) -> usize {
    let Some(control) = (unsafe { resolve_control_input(base, candidates) }) else {
        tracing::warn!("intimacy::prompt: failed to resolve control input for slot {unique_id:#x}");
        return 0;
    };
    unsafe { register_slot(base, sys, unique_id, control, initial_label, explicit_sort_order, &[], &[], false) }
}

/// Everything the prompt needs is set before it is registered. Fork: `flags`, `types`, and whether it is on from the start.
unsafe fn register_slot(
    base: usize,
    sys: usize,
    unique_id: u64,
    (ctrl_name, input_id, input_flag): (&'static str, u16, u8),
    initial_label: &str,
    explicit_sort_order: Option<i32>,
    flags: &[u32],
    types: &[u32],
    shown: bool,
) -> usize {
    let rage_alloc: unsafe extern "win64" fn(usize) -> usize =
        unsafe { std::mem::transmute(base + RVA_RAGE_ALLOC) };
    let prompt = unsafe { rage_alloc(UIPROMPT_SIZE) };
    if !is_valid_ptr(prompt) {
        tracing::error!("intimacy::prompt: RAGE alloc(0xD00) failed for slot {unique_id:#x}");
        return 0;
    }

    let mut params = AlignedPromptParams { bytes: [0u8; 0xC0] };
    let params_ctor: unsafe extern "win64" fn(*mut AlignedPromptParams) -> *mut AlignedPromptParams =
        unsafe { std::mem::transmute(base + RVA_UIPROMPT_PARAMS_CTOR) };
    let prompt_ctor: unsafe extern "win64" fn(usize, *const AlignedPromptParams) -> usize =
        unsafe { std::mem::transmute(base + RVA_UIPROMPT_CTOR) };
    let set_id: unsafe extern "win64" fn(usize, u64) =
        unsafe { std::mem::transmute(base + RVA_UIPROMPT_SET_ID) };
    let set_std_mode: unsafe extern "win64" fn(usize) =
        unsafe { std::mem::transmute(base + RVA_UIPROMPT_SET_STD_MODE) };
    let add_ctrl: unsafe extern "win64" fn(usize, u16, u8) -> u32 =
        unsafe { std::mem::transmute(base + RVA_UIPROMPT_ADD_CONTROL) };
    let register: unsafe extern "win64" fn(usize, usize) =
        unsafe { std::mem::transmute(base + RVA_UIPROMPT_REGISTER) };

    unsafe {
        params_ctor(&mut params);
        prompt_ctor(prompt, &params);
        set_prompt_flag(base, prompt, FLAG_VISIBLE, shown);
        set_prompt_flag(base, prompt, FLAG_SCRIPT, true);
        set_prompt_flag(base, prompt, FLAG_IGNORE_DISABLED_CONTROL, true);
        for &f in flags {
            set_prompt_flag(base, prompt, f, true);
        }
        for &t in types {
            set_type(prompt, t, true);
        }
        set_id(prompt, unique_id);
        set_std_mode(prompt);
        let ctrl_idx = add_ctrl(prompt, input_id, input_flag);
        if let Some(order) = explicit_sort_order {
            std::ptr::write_volatile((prompt + UIPROMPT_EXPLICIT_ORDER_OFF) as *mut i32, order);
            std::ptr::write_volatile((prompt + UIPROMPT_USE_EXPLICIT_ORDER_OFF) as *mut u8, 1);
            std::ptr::write_volatile((prompt + UIPROMPT_SORT_ORDER_CACHE_OFF) as *mut i32, SORT_ORDER_UNSET);
        }
        if unique_id == PROMPT_ID_POLE {
            // It goes first from its first frame on.
            std::ptr::write_volatile((prompt + UIPROMPT_SCORE_OFF) as *mut f32, SCORE_FIRST);
        }
        set_prompt_text_cstr(base, prompt, initial_label);
        set_prompt_enabled(base, prompt, shown);
        register(sys, prompt);

        tracing::info!(
            "intimacy::prompt: registered native CUiPrompt slot {unique_id:#x} @ {prompt:#x} ctrl={ctrl_name} (id={input_id:#x}, flag={input_flag:#x}, idx={ctrl_idx}, order={explicit_sort_order:?})"
        );
    }

    prompt
}

fn ensure_initialized(mgr: &mut PromptManager, base: usize) -> bool {
    if mgr.init_attempted {
        return mgr.prologues_ok && mgr.slots[0].ptr != 0;
    }
    let Some(sys) = get_prompt_system(base) else {
        return false;
    };
    mgr.init_attempted = true;
    mgr.prologues_ok = verify_prompt_prologues(base);
    if !mgr.prologues_ok {
        return false;
    }

    unsafe {
        mgr.slots[0].ptr = create_and_register_slot(
            base,
            sys,
            PROMPT_ID_SPEND_TIME,
            PRIMARY_Y_HASHES,
            "Spend Time With Mandy",
            Some(0),
        );
        mgr.slots[1].ptr = create_and_register_slot(
            base,
            sys,
            PROMPT_ID_SEND_HOME,
            SECONDARY_X_HASHES,
            "Send Mandy Home",
            Some(1),
        );
        mgr.slots[2].ptr = create_and_register_slot(
            base,
            sys,
            PROMPT_ID_PHONE_BOOK,
            PHONE_ACCEPT_HASHES,
            "Text to Book",
            None,
        );
        mgr.slots[3].ptr = create_and_register_slot(
            base,
            sys,
            PROMPT_ID_FURNITURE,
            PRIMARY_Y_HASHES,
            "Use Bed with Mandy",
            None,
        );
        mgr.slots[4].ptr = create_and_register_slot(
            base,
            sys,
            PROMPT_ID_CAR_PRIMARY,
            SECONDARY_X_HASHES,
            "Use Front Seat with Mandy",
            None,
        );
        mgr.slots[5].ptr = create_and_register_slot(
            base,
            sys,
            PROMPT_ID_CAR_SECONDARY,
            CAR_SECONDARY_B_HASHES,
            "Use Backseat with Mandy",
            None,
        );
        mgr.slots[6].ptr = create_and_register_slot(
            base,
            sys,
            PROMPT_ID_ESCORT_PRIMARY,
            PRIMARY_Y_HASHES,
            "Dance on Pole",
            Some(0),
        );
        mgr.slots[7].ptr = create_and_register_slot(
            base,
            sys,
            PROMPT_ID_ESCORT_SECONDARY,
            SECONDARY_X_HASHES,
            "Strip / Restore Outfit",
            Some(1),
        );
        mgr.slots[8].ptr = create_and_register_slot(
            base,
            sys,
            PROMPT_ID_ESCORT_CANCEL,
            CAR_SECONDARY_B_HASHES,
            "Stop Dancing",
            Some(2),
        );
        mgr.slots[9].ptr = create_and_register_slot(
            base,
            sys,
            PROMPT_ID_FLIRT,
            PRIMARY_Y_HASHES,
            "Flirt",
            None,
        );
    }

    let ok = mgr.slots[0].ptr != 0;
    READY.store(ok, Ordering::Release);
    ok
}

/// Fork: gives a prompt a type or takes it away.
unsafe fn set_type(prompt: usize, t: u32, on: bool) {
    let types = unsafe { &*((prompt + UIPROMPT_TYPES_OFF) as *const std::sync::atomic::AtomicU32) };
    if on {
        types.fetch_or(1 << t, Ordering::AcqRel);
    } else {
        types.fetch_and(!(1 << t), Ordering::AcqRel);
    }
}

fn apply_slot(base: usize, slot: &mut PromptSlot, text: Option<&str>) {
    if slot.ptr == 0 {
        return;
    }
    match text {
        Some(lbl) if !lbl.is_empty() => {
            let lang = crate::lang::stamp();
            if slot.last_text != lbl || slot.last_lang != lang {
                unsafe { set_prompt_text_cstr(base, slot.ptr, lbl) };
                slot.last_text.clear();
                slot.last_text.push_str(lbl);
                slot.last_lang = lang;
            }
            if !slot.visible {
                unsafe {
                    set_prompt_flag(base, slot.ptr, FLAG_VISIBLE, true);
                    set_prompt_enabled(base, slot.ptr, true);
                }
                slot.visible = true;
                slot.prev_pressed = false;
                slot.armed_release = false;
            }
        }
        _ => {
            if slot.visible {
                unsafe {
                    set_prompt_enabled(base, slot.ptr, false);
                    set_prompt_flag(base, slot.ptr, FLAG_VISIBLE, false);
                }
                slot.visible = false;
                slot.prev_pressed = false;
                slot.armed_release = false;
            }
        }
    }
}

#[inline]
fn step_slot_latch(prev_pressed: &mut bool, armed_release: &mut bool, down: bool) -> bool {
    if !*armed_release {
        if !down {
            *armed_release = true;
        }
        *prev_pressed = down;
        return false;
    }
    let edge = down && !*prev_pressed;
    *prev_pressed = down;
    edge
}

pub(crate) fn pad_btn_input_candidates(btn: u32) -> &'static [&'static str] {
    match btn {
        gamepad::BTN_A => &["INPUT_CONTEXT_A", "INPUT_FRONTEND_ACCEPT", "INPUT_SPRINT"],
        gamepad::BTN_B => &["INPUT_CONTEXT_B", "INPUT_FRONTEND_CANCEL", "INPUT_MELEE_ATTACK_LIGHT"],
        gamepad::BTN_X => &["INPUT_CONTEXT_X", "INPUT_FRONTEND_X", "INPUT_JUMP", "INPUT_RELOAD"],
        gamepad::BTN_Y => &["INPUT_CONTEXT_Y", "INPUT_FRONTEND_Y", "INPUT_ENTER", "INPUT_PICKUP"],
        gamepad::BTN_LB => &["INPUT_FRONTEND_LB", "INPUT_OPEN_WHEEL_MENU", "INPUT_GAME_MENU_TAB_LEFT"],
        gamepad::BTN_RB => &["INPUT_FRONTEND_RB", "INPUT_COVER", "INPUT_GAME_MENU_TAB_RIGHT"],
        gamepad::BTN_LT => &["INPUT_CONTEXT_LT", "INPUT_FRONTEND_LT", "INPUT_AIM"],
        gamepad::BTN_RT => &["INPUT_CONTEXT_RT", "INPUT_FRONTEND_RT", "INPUT_ATTACK"],
        gamepad::BTN_LTHUMB => &["INPUT_FRONTEND_LS", "INPUT_DUCK", "INPUT_SPECIAL_ABILITY"],
        gamepad::BTN_RTHUMB => &["INPUT_FRONTEND_RS", "INPUT_LOOK_BEHIND", "INPUT_SPECIAL_ABILITY_SECONDARY"],
        gamepad::BTN_DPAD_UP => &["INPUT_FRONTEND_UP", "INPUT_PHONE"],
        gamepad::BTN_DPAD_DOWN => &["INPUT_FRONTEND_DOWN", "INPUT_HUD_SPECIAL"],
        gamepad::BTN_DPAD_LEFT => &["INPUT_FRONTEND_LEFT", "INPUT_SELECT_QUICKSELECT_SIDEARMS_LEFT"],
        gamepad::BTN_DPAD_RIGHT => &["INPUT_FRONTEND_RIGHT", "INPUT_SELECT_QUICKSELECT_SIDEARMS_RIGHT"],
        gamepad::BTN_START => &["INPUT_FRONTEND_PAUSE", "INPUT_FRONTEND_PAUSE_ALTERNATE"],
        gamepad::BTN_BACK => &["INPUT_FRONTEND_SELECT", "INPUT_NEXT_CAMERA"],
        _ => &[],
    }
}

unsafe fn resolve_control_by_names(base: usize, names: &[&'static str]) -> Option<(&'static str, u16, u8)> {
    let lookup: unsafe extern "win64" fn(usize, *mut [u8; 4], u32) =
        unsafe { std::mem::transmute(base + RVA_CONTROL_HASH_TO_INPUT) };
    let map_ptr = base + RVA_CONTROL_HASH_MAP;
    for &name in names {
        let hash = joaat(name);
        let mut out = [0u8; 4];
        unsafe { lookup(map_ptr, &mut out, hash) };
        let input_id = u16::from_le_bytes([out[0], out[1]]);
        let input_flag = out[2];
        if input_id != 0 && input_flag != 0 {
            return Some((name, input_id, input_flag));
        }
    }
    None
}

/// Live-updates `CUiPrompt::m_controls` (`[prompt + 0x30..0x44]`) to match the player's
/// full native `PadBind` (or restores the default `INPUT_CONTEXT_Y`/`X` when `PadBind::NONE`),
/// configures the game's native 2-slot bucket coexistence (`FLAG_ALLOW_CONCURRENT_MODES` bit 13 +
/// `[prompt + 0xC7A] = 1`/`2`) whenever both crib prompts share a physical button, refreshes
/// explicit HUD sort order, and marks `[prompt + 0xC7C] |= 0x02` so `CPromptSystem::BeginFrame`
/// rebuilds control buckets cleanly.
unsafe fn sync_slot_controls(
    base: usize,
    slot: &mut PromptSlot,
    slot_idx: usize,
    pad_bind: PadBind,
    allow_shared: bool,
) {
    if slot.ptr == 0 || (slot.last_pad_bind == Some(pad_bind) && slot.shared_control == allow_shared) {
        return;
    }
    let default_cands = if slot_idx == 0 { PRIMARY_Y_HASHES } else { SECONDARY_X_HASHES };
    let mut resolved: Vec<(&'static str, u16, u8)> = Vec::new();
    let mut matched = true;

    if pad_bind == PadBind::NONE {
        if let Some(c) = unsafe { resolve_control_input(base, default_cands) } {
            resolved.push(c);
        }
    } else {
        if pad_bind.modifier != 0 {
            if let Some(c) = unsafe { resolve_control_by_names(base, pad_btn_input_candidates(pad_bind.modifier)) } {
                resolved.push(c);
            } else {
                matched = false;
            }
        }
        let names = pad_btn_input_candidates(pad_bind.button);
        if let Some(c) = unsafe { resolve_control_by_names(base, names) } {
            resolved.push(c);
        } else {
            matched = false;
        }
        if resolved.is_empty() {
            matched = false;
            if let Some(c) = unsafe { resolve_control_input(base, default_cands) } {
                resolved.push(c);
            }
        }
    }

    if resolved.is_empty() {
        return;
    }

    let slot_mask = control_slot_mask(slot_idx, allow_shared);
    unsafe {
        if slot_mask != 0 {
            std::ptr::write_volatile((slot.ptr + UIPROMPT_CONTROL_SLOT_MASK_OFF) as *mut u16, slot_mask);
            set_prompt_flag(base, slot.ptr, FLAG_ALLOW_CONCURRENT_MODES, true);
        } else {
            set_prompt_flag(base, slot.ptr, FLAG_ALLOW_CONCURRENT_MODES, false);
            std::ptr::write_volatile((slot.ptr + UIPROMPT_CONTROL_SLOT_MASK_OFF) as *mut u16, 0);
        }

        let base_entries = (slot.ptr + UIPROMPT_CONTROLS_OFF) as *mut u8;
        std::ptr::write_bytes(base_entries, 0, 16);
        for (i, &(_, id, flag)) in resolved.iter().take(4).enumerate() {
            let entry = base_entries.add(i * 4);
            std::ptr::write_unaligned(entry as *mut u16, id);
            *entry.add(2) = flag;
            *entry.add(3) = 0;
        }
        let count_ptr = (slot.ptr + UIPROMPT_CONTROL_COUNT_OFF) as *mut i32;
        std::ptr::write_volatile(count_ptr, resolved.len().min(4) as i32);

        // Invalidate cached `sort_order` so `FillHudData` (`0x14047E55C`) recomputes from explicit `0xC00`.
        std::ptr::write_volatile((slot.ptr + UIPROMPT_SORT_ORDER_CACHE_OFF) as *mut i32, SORT_ORDER_UNSET);

        // Trigger `CPromptSystem::BeginFrame` (`0x14097C340` -> `0x1456E1B90`) to rebuild control buckets.
        let rt_flags = (slot.ptr + UIPROMPT_RUNTIME_FLAGS_OFF) as *mut u8;
        let prev_rt = std::ptr::read_volatile(rt_flags);
        std::ptr::write_volatile(rt_flags, prev_rt | UIPROMPT_RUNTIME_FLAG_DIRTY_BUCKETS);

        if let Some(mode) = rd::<usize>(slot.ptr + UIPROMPT_MODE_OFF)
            && is_valid_ptr(mode)
        {
            std::ptr::write_volatile((mode + STD_MODE_PRESSED_BITS_OFF) as *mut u16, 0);
            std::ptr::write_volatile((mode + STD_MODE_PROGRESS_OFF) as *mut f32, 0.0);
        }

        let dirty = (slot.ptr + UIPROMPT_DIRTY_OFF) as *mut u8;
        *dirty |= 2;
        let after: unsafe extern "win64" fn(usize, usize) =
            std::mem::transmute(base + RVA_UIPROMPT_AFTER_SET_TEXT);
        after(slot.ptr, 0);
        if slot.visible {
            set_prompt_enabled(base, slot.ptr, false);
            set_prompt_flag(base, slot.ptr, FLAG_VISIBLE, false);
            slot.visible = false;
        }
    }

    let names: Vec<&str> = resolved.iter().map(|(n, _, _)| *n).collect();
    tracing::info!(
        "intimacy::prompt: slot {slot_idx} controls -> [{}] (bind={}, matched={matched}, concurrent_f13={}, slot_mask={slot_mask:#x})",
        names.join(" + "),
        pad_bind.format_ini(),
        slot_mask != 0
    );
    if slot.first != 0 {
        // Another key: that one may be free.
        unsafe { std::ptr::write_volatile((slot.ptr + UIPROMPT_SCORE_OFF) as *mut f32, 0.0) };
        (slot.first, slot.won) = (0, false);
    }
    slot.last_pad_bind = Some(pad_bind);
    slot.shared_control = allow_shared;
    slot.ctrl_count = resolved.len().min(4) as u8;
    slot.pad_matched = matched;
    slot.prev_pressed = false;
    slot.armed_release = false;
}

#[inline]
fn eval_slot_down(ctrl_count: u8, bits: u8, progress: f32, kb_active: bool) -> bool {
    if ctrl_count >= 2 {
        if kb_active {
            // Physical keyboard key active with default Game Prompt (`spend_time = None`):
            // the Xbox title maps control[1] (e.g. `INPUT_CONTEXT_Y` -> `F`, `INPUT_CONTEXT_X` -> `Space`).
            let action_bit: u8 = 1u8 << (ctrl_count - 1);
            (bits & action_bit) != 0
        } else {
            // Controller / idle: require ALL bound controls simultaneously (e.g. `LB + Y` => bits & 0x3 == 0x3)
            // so a bare `Y`/`X` press or 1-frame release lag (`bits = 0x2, progress = 0.00`) NEVER fires.
            let req_mask: u8 = (1u8 << ctrl_count) - 1;
            (bits & req_mask) == req_mask
        }
    } else {
        (bits & 1) != 0 || progress > 0.5
    }
}

/// Fork: the buttons of `slots[6..9]`, the rows of the dances, the club and the clients.
const ESCORT_BUTTONS: [u32; 3] = [gamepad::BTN_Y, gamepad::BTN_X, gamepad::BTN_B];

/// Fork: those rows have another owner, or a question was open: a key that is down now is not for them.
static ESCORT_REARM: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Fork: the third of those rows is asked for: on the keyboard it stops a dance with R (`stop_box.rs`).
static CANCEL_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub fn cancel_row_on() -> bool {
    CANCEL_ON.load(Ordering::Acquire)
}

/// Fork: the aim control of the keyboard is held, on the device itself: the game writes whoever is aimed at below its list.
pub fn aim_down() -> bool {
    /// It is the right mouse button if the game does not say another one.
    const RIGHT_BUTTON: i32 = 2;
    key_down(RIGHT_BUTTON) || crate::keybinds::keys_of_button(gamepad::BTN_LT).into_iter().any(key_down)
}

/// Fork: how many options the game draws now, its own and those of every mod, or what of it cannot be read.
pub fn count_rows() -> Result<usize, &'static str> {
    let base = BASE.load(Ordering::Acquire);
    let Some(sys) = get_prompt_system(base) else {
        let there = base != 0 && unsafe { rd::<usize>(base + RVA_PROMPT_SYSTEM_PTR) }.is_some_and(is_valid_ptr);
        return Err(if there { "the prompt system is not active (+0xE8)" } else { "no prompt system" });
    };
    let list = unsafe { rd::<usize>(sys + PROMPT_SYSTEM_LIST_OFF) }.filter(|&l| is_valid_ptr(l)).ok_or("no list (+0x118)")?;
    let count = usize::from(unsafe { rd::<u16>(sys + PROMPT_SYSTEM_COUNT_OFF) }.ok_or("no count (+0x120)")?);
    if count > 1_024 {
        return Err("the count is over 1024 (+0x120)");
    }
    let all: Vec<usize> = (0..count).filter_map(|i| unsafe { rd::<usize>(list + i * 8) }).filter(|&p| is_valid_ptr(p)).collect();
    if let Some(ours) = our_rows() {
        let found = ours.iter().filter(|p| all.contains(p)).count();
        static SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        if !ours.is_empty() && !SAID.swap(true, Ordering::Relaxed) {
            tracing::info!("intimacy/prompt: the game's list: count={count}, readable={}, options of the mod in it: {found} of {}", all.len(), ours.len());
        }
        // Every option that is asked for is registered there: without ours it is not that list.
        if found == 0 && !ours.is_empty() {
            return Err("the options of the mod are not in the list");
        }
    }
    let drawn: Vec<usize> = all.into_iter().filter(|&p| is_drawn(p) == Some(true)).collect();
    log_counted(&drawn);
    Ok(drawn.len())
}

fn is_drawn(p: usize) -> Option<bool> {
    let on = unsafe { rd::<u64>(p + UIPROMPT_FLAGS_OFF) }? & 1 << FLAG_VISIBLE != 0;
    Some(on && unsafe { rd::<u8>(p + UIPROMPT_HIDDEN_WHY_OFF) }? == 0)
}

/// The options this mod asks for now. `None` when that cannot be told now.
fn our_rows() -> Option<Vec<usize>> {
    let m = PROMPTS.try_lock().ok()?;
    let all = m.slots.iter().chain(&m.scene).chain(&m.focus).chain(&m.car).chain(&m.talk).chain([&m.remove, &m.twerk, &m.pole, &m.moves, &m.hide]);
    Some(all.filter(|s| s.visible && s.ptr != 0).map(|s| s.ptr).collect())
}

/// Fork: how many those are, for when the game's cannot be counted.
pub fn own_rows() -> usize {
    static LAST: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    if let Some(ours) = our_rows() {
        LAST.store(ours.len(), Ordering::Relaxed);
    }
    LAST.load(Ordering::Relaxed)
}

/// Writes down which ones were counted, when they are more than three and not the same ones as before.
fn log_counted(drawn: &[usize]) {
    const LINES: u32 = 60;
    static SAID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    static LAST: Mutex<Vec<usize>> = Mutex::new(Vec::new());
    if drawn.len() <= 3 || SAID.load(Ordering::Relaxed) >= LINES {
        return;
    }
    let Ok(mut last) = LAST.try_lock() else { return };
    if *last == drawn {
        return;
    }
    *last = drawn.to_vec();
    for (i, &p) in drawn.iter().enumerate() {
        if SAID.fetch_add(1, Ordering::Relaxed) >= LINES {
            return;
        }
        tracing::info!(
            "intimacy/prompt: counted {} of {}: '{}' flags={:#x} types={:#x} control={:#x} why={}",
            i + 1,
            drawn.len(),
            text_of(p),
            unsafe { rd::<u64>(p + UIPROMPT_FLAGS_OFF) }.unwrap_or(0),
            unsafe { rd::<u32>(p + UIPROMPT_TYPES_OFF) }.unwrap_or(0),
            unsafe { rd::<u16>(p + UIPROMPT_CONTROLS_OFF) }.unwrap_or(0),
            unsafe { rd::<u8>(p + UIPROMPT_HIDDEN_WHY_OFF) }.unwrap_or(0xFF),
        );
    }
}

fn key_down(vk: i32) -> bool {
    #[cfg(test)]
    {
        crate::sim::input::on() && crate::sim::input::key() == vk
    }
    #[cfg(not(test))]
    {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
        (1..=254).contains(&vk) && unsafe { GetAsyncKeyState(vk) as u16 & 0x8000 != 0 }
    }
}

/// Fork: whether `button`, or a key that is that button for the game, is down on the device itself. The game's own bit
/// falls when it hides a row and rises again when it shows it, all with the same press.
fn really_down(button: u32) -> bool {
    #[cfg(test)]
    let pad = if crate::sim::input::on() { crate::sim::input::pad() } else { 0 };
    #[cfg(not(test))]
    let pad = gamepad::down_now();
    pad & button != 0 || crate::keybinds::keys_of_button(button).into_iter().any(key_down)
}

/// `button`: fork: a press only ends, and the row only answers for the first time, once that is seen up too.
fn poll_slot_triggered(slot: &mut PromptSlot, label: &str, kb_active: bool, button: Option<u32>) -> bool {
    if !slot.visible || !is_valid_ptr(slot.ptr) {
        slot.prev_pressed = false;
        slot.armed_release = false;
        return false;
    }
    let Some(mode) = (unsafe { rd::<usize>(slot.ptr + UIPROMPT_MODE_OFF) }) else {
        return false;
    };
    if !is_valid_ptr(mode) {
        return false;
    }
    let bits = unsafe { rd::<u8>(mode + STD_MODE_PRESSED_BITS_OFF) }.unwrap_or(0);
    let progress = unsafe { rd::<f32>(mode + STD_MODE_PROGRESS_OFF) }.unwrap_or(0.0);
    let down = eval_slot_down(slot.ctrl_count, bits, progress, kb_active)
        || (slot.prev_pressed || !slot.armed_release) && button.is_some_and(really_down);
    let triggered = step_slot_latch(&mut slot.prev_pressed, &mut slot.armed_release, down);
    if triggered {
        let log_lbl = if slot.last_text.is_empty() { label } else { slot.last_text.as_str() };
        tracing::info!(
            "intimacy::prompt: native CUiPrompt '{log_lbl}' triggered (slot={:#x}, mode={mode:#x}, bits={bits:#x}, progress={progress:.2}, kb_active={kb_active})",
            slot.ptr
        );
    }
    triggered
}

/// True when `slot_idx` (`0` = Spend Time, `1` = Send Home) successfully applied the player's
/// rebound controller `PadBind` onto the game's native `CUiPrompt::m_controls`.
pub fn slot_pad_matched(slot_idx: usize) -> bool {
    if !READY.load(Ordering::Acquire) || slot_idx >= 2 {
        return false;
    }
    PROMPTS.try_lock().map(|m| m.slots[slot_idx].pad_matched).unwrap_or(false)
}

/// Polls the game's native `CStandardPromptMode` input state for both registered crib prompts.
/// `kb_active` must be true ONLY when a physical keyboard key (not a controller button or its
/// release-lag frame) is actively driving input.
/// Returns `(primary_triggered, secondary_triggered)` on a clean rising edge after release.
pub fn poll_triggered(kb_active: bool) -> (bool, bool) {
    if !READY.load(Ordering::Acquire) {
        return (false, false);
    }
    let Ok(mut mgr) = PROMPTS.try_lock() else {
        return (false, false);
    };
    let primary = poll_slot_triggered(&mut mgr.slots[0], "Spend Time With Mandy", kb_active, None);
    let secondary = poll_slot_triggered(&mut mgr.slots[1], "Send Mandy Home", kb_active, None);
    (primary, secondary)
}

/// Polls the game's native `CStandardPromptMode` for the Fappages phone booking prompt (`slot[2]`).
pub fn poll_phone_book_triggered() -> bool {
    if !READY.load(Ordering::Acquire) {
        return false;
    }
    let Ok(mut mgr) = PROMPTS.try_lock() else {
        return false;
    };
    poll_slot_triggered(&mut mgr.slots[2], "Text to Book", false, None)
}

/// Clears trigger latch on the Fappages phone booking prompt (`slot[2]`).
pub fn reset_phone_book_latch() {
    if !READY.load(Ordering::Acquire) {
        return;
    }
    if let Ok(mut mgr) = PROMPTS.try_lock() {
        mgr.slots[2].prev_pressed = false;
        mgr.slots[2].armed_release = false;
    }
}

/// Shows or hides the Fappages phone booking `CUiPrompt` (`slot[2]`, bound to `INPUT_CELLPHONE_SELECT`).
/// Must be called on the script thread under `RVA_NATIVES_LOCK`.
pub fn set_phone_book_prompt(label: Option<&str>) {
    let base = BASE.load(Ordering::Acquire);
    if base == 0 {
        return;
    }
    let Ok(mut mgr) = PROMPTS.try_lock() else {
        return;
    };
    if label.is_none() {
        if !READY.load(Ordering::Acquire) {
            return;
        }
    } else if !ensure_initialized(&mut mgr, base) {
        return;
    }
    apply_slot(base, &mut mgr.slots[2], label);
}

/// Clears trigger edge latches while prompts are inactive/occluded so stale presses never fire later.
pub fn reset_trigger_latches() {
    if !READY.load(Ordering::Acquire) {
        return;
    }
    if let Ok(mut mgr) = PROMPTS.try_lock() {
        for slot in &mut mgr.slots[..2] {
            slot.prev_pressed = false;
            slot.armed_release = false;
        }
    }
}

/// Polls the game's native `CStandardPromptMode` for the context-specific furniture/wall/car prompts:
/// - On-foot furniture/wall (`slot[3]`, `[Y / E]`)
/// - Parked car primary (`slot[4]`, `[X / G]`: Front Seat / Car Hood / Car Trunk / Car Side)
/// - Parked car secondary (`slot[5]`, `[B]`: Backseat)
pub fn poll_furniture_triggered() -> (bool, bool) {
    if !READY.load(Ordering::Acquire) {
        return (false, false);
    }
    let Ok(mut mgr) = PROMPTS.try_lock() else {
        return (false, false);
    };
    let primary = poll_slot_triggered(&mut mgr.slots[3], "Use Furniture", false, None)
        || poll_slot_triggered(&mut mgr.slots[4], "Use Car", false, None);
    let secondary = poll_slot_triggered(&mut mgr.slots[5], "Use Backseat", false, None);
    (primary, secondary)
}

/// Clears trigger latches on all context-specific furniture/wall/car prompts (`slot[3..6]`).
pub fn reset_furniture_latch() {
    if !READY.load(Ordering::Acquire) {
        return;
    }
    if let Ok(mut mgr) = PROMPTS.try_lock() {
        for slot in &mut mgr.slots[3..6] {
            slot.prev_pressed = false;
            slot.armed_release = false;
        }
    }
}

/// Shows or hides context-specific furniture/wall/car `CUiPrompt` slots:
/// - `is_car == false`: shows `slot[3]` (`[Y / E]`) for Bed/Couch/Chair/Table/Counter/Wall, and
///   optionally keeps `slot[1]` (`Send <Name> Home`, `dismiss_opt`) visible right underneath so
///   players can immediately dismiss their date after finishing a truck-bed, wall, or furniture scene.
/// - `is_car == true`: shows `slot[4]` (`[X / G]`) + optional `slot[5]` (`[B]`) so `[Y]` ALWAYS
///   enters/exits vehicles cleanly with zero conflict.
/// Must be called on the script thread under `RVA_NATIVES_LOCK`.
pub fn set_furniture_prompts(
    primary: Option<&str>,
    secondary: Option<&str>,
    is_car: bool,
    dismiss_opt: Option<(&str, PadBind)>,
) {
    let base = BASE.load(Ordering::Acquire);
    if base == 0 {
        return;
    }
    let Ok(mut mgr) = PROMPTS.try_lock() else {
        return;
    };
    if primary.is_none() && secondary.is_none() && dismiss_opt.is_none() {
        if !mgr.init_attempted {
            return;
        }
        apply_slot(base, &mut mgr.slots[3], None);
        apply_slot(base, &mut mgr.slots[4], None);
        apply_slot(base, &mut mgr.slots[5], None);
        return;
    }
    if !ensure_initialized(&mut mgr, base) {
        return;
    }
    // Always hide base primary standing prompt while a real furniture/wall/car prompt is active.
    apply_slot(base, &mut mgr.slots[0], None);
    if is_car {
        apply_slot(base, &mut mgr.slots[1], None);
        apply_slot(base, &mut mgr.slots[3], None);
        apply_slot(base, &mut mgr.slots[4], primary);
        apply_slot(base, &mut mgr.slots[5], secondary);
    } else {
        apply_slot(base, &mut mgr.slots[4], None);
        apply_slot(base, &mut mgr.slots[5], None);
        apply_slot(base, &mut mgr.slots[3], primary);
        if let Some((d_lbl, d_pad)) = dismiss_opt {
            unsafe { sync_slot_controls(base, &mut mgr.slots[1], 1, d_pad, false) };
            apply_slot(base, &mut mgr.slots[1], Some(d_lbl));
        } else {
            apply_slot(base, &mut mgr.slots[1], None);
        }
    }
}

/// Updates the game's native bottom-right `CUiPrompt` slots (must be called on the script thread under `RVA_NATIVES_LOCK`),
/// dynamically syncing each slot's native button glyphs (`[prompt + 0x30]`) to the player's rebound `PadBind`
/// and hiding any active furniture/wall/car slots (`slot[3..6]`).
pub fn set_prompts_with_binds(
    primary: Option<&str>,
    primary_pad: PadBind,
    secondary: Option<&str>,
    secondary_pad: PadBind,
) {
    let base = BASE.load(Ordering::Acquire);
    if base == 0 {
        return;
    }
    let Ok(mut mgr) = PROMPTS.try_lock() else { return };
    if primary.is_none() && secondary.is_none() {
        if !mgr.init_attempted {
            return;
        }
    } else if !ensure_initialized(&mut mgr, base) {
        return;
    }
    apply_slot(base, &mut mgr.slots[3], None);
    apply_slot(base, &mut mgr.slots[4], None);
    apply_slot(base, &mut mgr.slots[5], None);
    let allow_shared = primary.is_some()
        && secondary.is_some()
        && slots_share_physical_button(primary_pad, secondary_pad);
    if primary.is_some() {
        unsafe { sync_slot_controls(base, &mut mgr.slots[0], 0, primary_pad, allow_shared) };
    }
    if secondary.is_some() {
        unsafe { sync_slot_controls(base, &mut mgr.slots[1], 1, secondary_pad, allow_shared) };
    }
    apply_slot(base, &mut mgr.slots[0], primary);
    apply_slot(base, &mut mgr.slots[1], secondary);
}

/// Immediately hides all crib & furniture native bottom-right `CUiPrompt` slots (leaving Fappages `slot[2]` untouched).
pub fn hide_all() {
    set_prompts_with_binds(None, PadBind::NONE, None, PadBind::NONE);
}

/// Returns `true` if any Escort / Strip Club prompt slot (`slot[6..9]`) is currently visible.
pub fn has_visible_escort_prompts() -> bool {
    let Ok(mgr) = PROMPTS.try_lock() else {
        return false;
    };
    mgr.slots[6..9].iter().any(|s| s.visible)
}

/// Shows or hides native bottom-right `CUiPrompt` slots for Lucia's Pole Dance, Street Twerk,
/// and Street Escort loops (`slot[6]` `[Y/E]`, `slot[7]` `[X/G]`, `slot[8]` `[B]`).
/// Must be called on the script thread under `RVA_NATIVES_LOCK`.
/// Returns `false` if `PROMPTS` mutex was transiently busy so the caller can retry next tick.
pub fn set_escort_prompts(primary: Option<&str>, secondary: Option<&str>, cancel: Option<&str>) -> bool {
    let base = BASE.load(Ordering::Acquire);
    if base == 0 {
        return true;
    }
    let Ok(mut mgr) = PROMPTS.try_lock() else {
        return false;
    };
    if primary.is_none() && secondary.is_none() && cancel.is_none() {
        if !mgr.init_attempted {
            return true;
        }
        apply_slot(base, &mut mgr.slots[6], None);
        apply_slot(base, &mut mgr.slots[7], None);
        apply_slot(base, &mut mgr.slots[8], None);
        CANCEL_ON.store(mgr.slots[8].visible, Ordering::Release);
        return true;
    }
    if !ensure_initialized(&mut mgr, base) {
        return true;
    }
    for (slot, text) in mgr.slots[6..9].iter_mut().zip([primary, secondary, cancel]) {
        // Fork: it is another option now: the press that is still going on was for the one before.
        if text.is_some_and(|t| t != slot.last_text) {
            slot.armed_release = false;
        }
        apply_slot(base, slot, text);
    }
    CANCEL_ON.store(mgr.slots[8].visible, Ordering::Release);
    true
}

/// Polls the game's native `CStandardPromptMode` for the Escort / Dance prompts (`slot[6..9]`):
/// returns `(primary_y, secondary_x, cancel_b)`.
pub fn poll_escort_triggered() -> (bool, bool, bool) {
    if !READY.load(Ordering::Acquire) {
        return (false, false, false);
    }
    let Ok(mut mgr) = PROMPTS.try_lock() else {
        return (false, false, false);
    };
    let rearm = ESCORT_REARM.swap(false, Ordering::AcqRel);
    let mut poll = |i: usize, label| {
        let slot = &mut mgr.slots[6 + i];
        slot.armed_release &= !rearm;
        poll_slot_triggered(slot, label, false, Some(ESCORT_BUTTONS[i]))
    };
    (poll(0, "Escort Primary"), poll(1, "Escort Secondary"), poll(2, "Escort Cancel"))
}

/// Clears trigger latches on all Escort / Dance prompt slots (`slot[6..9]`). Fork: at the next `poll_escort_triggered`, so
/// it is never lost because the prompts were in use.
pub fn reset_escort_latches() {
    ESCORT_REARM.store(true, Ordering::Release);
}

/// Shows or hides Jason's native Club / Street Flirt `CUiPrompt` (`slot[9]`, bound to `INPUT_CONTEXT_Y`).
/// Must be called on the script thread under `RVA_NATIVES_LOCK`.
pub fn set_flirt_prompt(label: Option<&str>) {
    let base = BASE.load(Ordering::Acquire);
    if base == 0 {
        return;
    }
    let Ok(mut mgr) = PROMPTS.try_lock() else {
        return;
    };
    if label.is_none() {
        if !mgr.init_attempted {
            return;
        }
        apply_slot(base, &mut mgr.slots[9], None);
        return;
    }
    if !ensure_initialized(&mut mgr, base) {
        return;
    }
    apply_slot(base, &mut mgr.slots[9], label);
}

/// Polls the game's native `CStandardPromptMode` for Jason's Club / Street Flirt prompt (`slot[9]`).
pub fn poll_flirt_triggered() -> bool {
    if !READY.load(Ordering::Acquire) {
        return false;
    }
    let Ok(mut mgr) = PROMPTS.try_lock() else {
        return false;
    };
    poll_slot_triggered(&mut mgr.slots[9], "Flirt", false, None)
}

/// Clears trigger latch on Jason's Flirt prompt (`slot[9]`).
pub fn reset_flirt_latch() {
    if !READY.load(Ordering::Acquire) {
        return;
    }
    if let Ok(mut mgr) = PROMPTS.try_lock() {
        mgr.slots[9].prev_pressed = false;
        mgr.slots[9].armed_release = false;
    }
}

/// Fork: shows the scene controls in `hints`, or hides them all with `None`. They have their own prompts,
/// apart from `slots[0..=9]`. Returns how many are visible, or `None` when the prompt lock was busy and
/// the caller must try again. Must be called under `RVA_NATIVES_LOCK`.
pub fn set_scene_hints(hints: Option<&[Option<crate::scene_prompts::Hint>; 3]>) -> Option<usize> {
    let base = BASE.load(Ordering::Acquire);
    if base == 0 {
        return Some(0);
    }
    let mut mgr = PROMPTS.try_lock().ok()?;
    let Some(hints) = hints else {
        for slot in &mut mgr.scene {
            apply_slot(base, slot, None);
        }
        return Some(0);
    };
    if !ensure_initialized(&mut mgr, base) {
        return Some(0);
    }
    if !mgr.scene_created {
        let Some(sys) = get_prompt_system(base) else { return Some(0) };
        mgr.scene_created = true;
        const FIRST: [&[(&str, u32)]; 3] = [CAR_SECONDARY_B_HASHES, PRIMARY_Y_HASHES, SECONDARY_X_HASHES];
        for (i, slot) in mgr.scene.iter_mut().enumerate() {
            slot.ptr = unsafe {
                create_and_register_slot(base, sys, PROMPT_ID_SCENE[i], FIRST[i], "Scene", Some(i as i32))
            };
        }
    }
    for (i, (slot, hint)) in mgr.scene.iter_mut().zip(hints).enumerate() {
        let Some(hint) = hint else {
            apply_slot(base, slot, None);
            continue;
        };
        unsafe { sync_slot_controls(base, slot, 10 + i, PadBind::single(hint.button), false) };
        // Without its own button it would show another one's icon.
        let text = (slot.pad_matched && slot.last_pad_bind.is_some()).then_some(hint.text.as_str());
        apply_slot(base, slot, text);
    }
    Some(mgr.scene.iter().filter(|s| s.visible).count())
}

/// Fork: a row of the mod that is on Y as it comes is on screen.
pub fn y_in_use() -> bool {
    READY.load(Ordering::Acquire)
        && PROMPTS.try_lock().map_or(true, |m| [0, 3, 6, 9].iter().any(|&i| m.slots[i].visible) || m.focus.iter().any(|s| s.visible))
}

/// Fork: shows "Remove" on Y while the phone is out, or hides it. `None` when the prompt lock was busy. Must be called
/// under `RVA_NATIVES_LOCK`. The app's own rows are not touched. It goes before any other option on Y, which has its
/// button back as soon as the row is hidden.
pub fn set_remove_prompt(text: Option<&str>) -> Option<Row> {
    let base = BASE.load(Ordering::Acquire);
    let mut mgr = PROMPTS.try_lock().ok()?;
    if base == 0 || text.is_none() || !ensure_initialized(&mut mgr, base) {
        let slot = &mut mgr.remove;
        if slot.visible {
            apply_slot(base, slot, None);
            unsafe { decide_again(slot.ptr) };
        }
        return Some(focus_row(slot));
    }
    let slot = &mut mgr.remove;
    if slot.ptr == 0
        && let Some(sys) = get_prompt_system(base)
        && let Some(control) = unsafe { resolve_control_by_names(base, &["INPUT_FRONTEND_Y", "INPUT_CONTEXT_Y"]) }
    {
        slot.ptr = unsafe { register_slot(base, sys, PROMPT_ID_REMOVE, control, "Remove", None, &[], &[], false) };
    }
    // If its control is off while the phone is out, that does not matter: the press is read by the mod.
    if matches!(focus_row(slot).why, 12 | 13 | 39) {
        unsafe { set_type(slot.ptr, TYPE_NO_CONTROL_CHECK, true) };
    }
    let was = slot.visible;
    apply_slot(base, slot, text);
    // Before any other option on Y, and still so if the game counts the score again.
    if slot.ptr != 0 && slot.visible {
        let score = (slot.ptr + UIPROMPT_SCORE_OFF) as *mut f32;
        unsafe {
            if !was || std::ptr::read_volatile(score) != SCORE_FIRST {
                std::ptr::write_volatile(score, SCORE_FIRST);
                decide_again(slot.ptr);
            }
        }
    }
    Some(focus_row(slot))
}

/// Fork: what became of one of the focus rows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Row {
    /// Asked for. Whether the game draws it is `why`: 0 it does, anything else is its reason not to.
    pub on: bool,
    pub why: u8,
    pub flags: u64,
    pub control: u16,
    pub types: u32,
    /// Its place in the game's list, once drawn.
    pub place: i32,
}

fn focus_row(slot: &PromptSlot) -> Row {
    let on = slot.visible && slot.ptr != 0;
    let at = |off| on.then_some(slot.ptr + off);
    Row {
        on,
        why: at(UIPROMPT_HIDDEN_WHY_OFF).and_then(|p| unsafe { rd::<u8>(p) }).unwrap_or(0xFF),
        flags: at(UIPROMPT_FLAGS_OFF).and_then(|p| unsafe { rd::<u64>(p) }).unwrap_or(0),
        control: at(UIPROMPT_CONTROLS_OFF).and_then(|p| unsafe { rd::<u16>(p) }).unwrap_or(0),
        types: at(UIPROMPT_TYPES_OFF).and_then(|p| unsafe { rd::<u32>(p) }).unwrap_or(0),
        place: at(UIPROMPT_SORT_ORDER_CACHE_OFF).and_then(|p| unsafe { rd::<i32>(p) }).unwrap_or(SORT_ORDER_UNSET),
    }
}

/// The game's reasons not to draw a prompt, as far as they are known.
pub fn why_hidden(why: u8) -> &'static str {
    match why {
        0 => "drawn",
        1 | 2 => "not registered yet",
        3 | 36 => "another option has its button",
        9 | 10 => "left out by the game's prompt filter",
        12 => "input is off",
        13 => "its control is not in use right now",
        16 | 38 => "out of range",
        19 => "switched off",
        33 => "waiting for its picture",
        34 => "not in the group on screen",
        39 => "its control is switched off",
        _ => "not known",
    }
}

/// Fork: shows the rows on whoever the player focuses, `(text, button)` each, or hides them. `None` when the
/// prompt lock was busy. Must be called under `RVA_NATIVES_LOCK`.
///
/// Fork 5 registered its row with another control and set the flags and its own control afterwards; it only
/// showed once the lock-on was over. In the two mods whose rows do show, all of it is set before.
pub fn set_focus_prompts(want: [Option<(&str, u32)>; 3]) -> Option<[Row; 3]> {
    const NONE: Row = Row { on: false, why: 0xFF, flags: 0, control: 0, types: 0, place: SORT_ORDER_UNSET };
    let base = BASE.load(Ordering::Acquire);
    if base == 0 {
        return Some([NONE; 3]);
    }
    let mut mgr = PROMPTS.try_lock().ok()?;
    if want.iter().any(|w| w.is_some()) && !ensure_initialized(&mut mgr, base) {
        return Some([NONE; 3]);
    }
    for (i, want) in want.into_iter().enumerate() {
        set_lock_on_row(base, &mut mgr.focus[i], PROMPT_ID_FOCUS[i], 13 + i, FOCUS_TYPES[i], want, true);
    }
    Some([0, 1, 2].map(|i| focus_row(&mgr.focus[i])))
}

/// One row that is drawn while he holds the focus. `may_always`: it may have `TYPE_ALWAYS` if it needs it.
fn set_lock_on_row(base: usize, slot: &mut PromptSlot, id: u64, idx: usize, types: &[u32], want: Option<(&str, u32)>, may_always: bool) {
    // Never of that type while it is not wanted, or while it is not known that no mission is on.
    let always = slot.always && may_always && want.is_some() && mission_flag() == Some(false);
    if slot.ptr != 0 && !always {
        unsafe { set_type(slot.ptr, TYPE_ALWAYS, false) };
    }
    let Some((text, button)) = want else {
        apply_slot(base, slot, None);
        return;
    };
    if slot.ptr == 0 {
        let Some(sys) = get_prompt_system(base) else { return };
        // Without its own button it would show another key's icon.
        let Some(control) = (unsafe { resolve_control_by_names(base, pad_btn_input_candidates(button)) }) else { return };
        slot.ptr = unsafe { register_slot(base, sys, id, control, text, None, &FLAGS_LOCK_ON, types, true) };
        if slot.ptr != 0 {
            slot.visible = true;
            slot.last_text = text.to_owned();
            slot.last_lang = crate::lang::stamp();
            slot.last_pad_bind = Some(PadBind::single(button));
        }
        return;
    }
    unsafe { sync_slot_controls(base, slot, idx, PadBind::single(button), false) };
    let text = (slot.pad_matched && slot.last_pad_bind.is_some()).then_some(text);
    apply_slot(base, slot, text);
    if always && slot.visible {
        unsafe { set_type(slot.ptr, TYPE_ALWAYS, true) };
    }
}

/// Fork: shows "Twerk" on `button`, or hides it. As `set_focus_prompts`, but it never takes its button from another
/// option: one that is on it stays, and this one is not drawn. `alone`: he focuses nobody.
pub fn set_twerk_row(want: Option<(&str, u32)>, alone: bool) -> Option<Row> {
    let base = BASE.load(Ordering::Acquire);
    let mut mgr = PROMPTS.try_lock().ok()?;
    let ready = base != 0 && (want.is_none() || ensure_initialized(&mut mgr, base));
    if ready {
        set_lock_on_row(base, &mut mgr.twerk, PROMPT_ID_TWERK, 16, &[TYPE_NO_CONTROL_CHECK], want, alone);
    }
    Some(focus_row(&mgr.twerk))
}

/// Fork: "Dance on Pole", in the same way as "Twerk", but it goes before any other option on its button from its first
/// frame on: "Inspect" of the game is on C too. That one has its button back as soon as the row is hidden. With the usual
/// keys the game itself puts it above "Twerk": by the control, as the second answer on somebody is above the first.
pub fn set_pole_row(want: Option<(&str, u32)>, alone: bool) -> Option<Row> {
    let base = BASE.load(Ordering::Acquire);
    let mut mgr = PROMPTS.try_lock().ok()?;
    let ready = base != 0 && (want.is_none() || ensure_initialized(&mut mgr, base));
    if ready {
        let slot = &mut mgr.pole;
        let was = slot.visible;
        set_lock_on_row(base, slot, PROMPT_ID_POLE, 19, &[TYPE_NO_CONTROL_CHECK], want, alone);
        if slot.ptr != 0 && slot.visible {
            // Another key begins again at 0, and the game may count it again.
            let score = (slot.ptr + UIPROMPT_SCORE_OFF) as *mut f32;
            unsafe {
                if !was || std::ptr::read_volatile(score) != SCORE_FIRST {
                    std::ptr::write_volatile(score, SCORE_FIRST);
                    decide_again(slot.ptr);
                }
            }
            slot.first = slot.first.max(1);
        } else if was {
            unsafe { decide_again(slot.ptr) };
        }
    }
    Some(focus_row(&mgr.pole))
}

/// Fork: shows the row about moving her with the icon of `button`, below the dance's own three, or hides it. It only
/// informs. `None` when the prompts were busy.
pub fn set_move_row(want: Option<(&str, u32)>) -> Option<Row> {
    let base = BASE.load(Ordering::Acquire);
    let mut mgr = PROMPTS.try_lock().ok()?;
    let ready = base != 0 && (want.is_none() || ensure_initialized(&mut mgr, base));
    let slot = &mut mgr.moves;
    match want.filter(|_| ready) {
        None => apply_slot(base, slot, None),
        Some((text, button)) => {
            if slot.ptr == 0
                && let Some(sys) = get_prompt_system(base)
                // Without its own button it would show another one's icon.
                && let Some(control) = unsafe { resolve_control_by_names(base, pad_btn_input_candidates(button)) }
            {
                slot.ptr = unsafe { register_slot(base, sys, PROMPT_ID_MOVE, control, text, Some(3), &[], &[], false) };
                slot.last_pad_bind = Some(PadBind::single(button));
            }
            // Its control may be off while she dances: the row is not what reads it.
            if matches!(focus_row(slot).why, 12 | 13 | 39) {
                unsafe { set_type(slot.ptr, TYPE_NO_CONTROL_CHECK, true) };
            }
            unsafe { sync_slot_controls(base, slot, 17, PadBind::single(button), false) };
            let text = (slot.pad_matched && slot.last_pad_bind.is_some()).then_some(text);
            apply_slot(base, slot, text);
        }
    }
    Some(focus_row(slot))
}

/// Fork: shows "Hide" with the icons of `bind`, below the options inside a car, or hides it. It only informs, and as
/// "Twerk" it never takes a button from another option: then it is not drawn. `None` when the prompts were busy.
pub fn set_hide_row(want: Option<(&str, PadBind)>) -> Option<Row> {
    let base = BASE.load(Ordering::Acquire);
    let mut mgr = PROMPTS.try_lock().ok()?;
    let ready = base != 0 && (want.is_none() || ensure_initialized(&mut mgr, base));
    let slot = &mut mgr.hide;
    match want.filter(|_| ready) {
        None => apply_slot(base, slot, None),
        Some((text, bind)) => {
            if slot.ptr == 0
                && let Some(sys) = get_prompt_system(base)
                && let Some(control) = unsafe { resolve_control_by_names(base, pad_btn_input_candidates(bind.button)) }
            {
                // After the five rows of `car_rows.rs`. The other button of two is added below.
                slot.ptr = unsafe { register_slot(base, sys, PROMPT_ID_HIDE, control, text, Some(5), &[], &[TYPE_NO_CONTROL_CHECK], false) };
            }
            unsafe { sync_slot_controls(base, slot, 18, bind, false) };
            let text = (slot.pad_matched && slot.last_pad_bind.is_some()).then_some(text);
            apply_slot(base, slot, text);
        }
    }
    Some(focus_row(slot))
}

/// Fork: whether the game draws all the rows of the dances and clients that are asked for, and there are some. `None`
/// when that cannot be told now.
pub fn escort_rows_drawn() -> Option<bool> {
    let m = PROMPTS.try_lock().ok()?;
    let mut rows = m.slots[6..9].iter().filter(|s| s.visible).peekable();
    Some(rows.peek().is_some() && rows.all(|s| focus_row(s).why == 0))
}

/// Fork, for the log: why they are not.
pub fn escort_rows_why() -> String {
    let Ok(m) = PROMPTS.try_lock() else { return "busy".into() };
    m.slots[6..9].iter().map(|s| if s.visible { why_hidden(focus_row(s).why) } else { "not asked for" }).collect::<Vec<_>>().join(", ")
}

/// Fork, for the log: the ones another option took the button from, and every option the game draws then.
pub fn log_who_has_the_button() {
    let lost: Vec<(usize, u16)> = {
        let Ok(m) = PROMPTS.try_lock() else { return };
        m.slots[6..9].iter().filter(|s| s.visible).map(|s| (s.ptr, focus_row(s))).filter(|(_, r)| matches!(r.why, 3 | 36)).map(|(p, r)| (p, r.control)).collect()
    };
    for (p, control) in lost {
        log_others(BASE.load(Ordering::Acquire), p, &format!("drawn while '{}' (control={control:#x}) lost its button", text_of(p)), &[0]);
    }
}

/// Whether the game draws "Twerk" now. `None` when that cannot be told.
pub fn twerk_drawn() -> Option<bool> {
    let row = focus_row(&PROMPTS.try_lock().ok()?.twerk);
    Some(row.on && row.why == 0)
}

/// The same for "Dance on Pole".
pub fn pole_drawn() -> Option<bool> {
    let row = focus_row(&PROMPTS.try_lock().ok()?.pole);
    Some(row.on && row.why == 0)
}

/// "Twerk" was not drawn for `looks` looks, for another reason than its button: with nobody focused it is drawn
/// without the game's checks from now on, as the other rows on the focus are. True when that changed.
pub fn help_twerk_row(row: Row, looks: u8, alone: bool) -> bool {
    PROMPTS.try_lock().is_ok_and(|mut m| help_own_row(&mut m.twerk, row, looks, alone))
}
/// The same for "Dance on Pole", which goes before the others on its button. Says what was done.
pub fn help_pole_row(row: Row, looks: u8, alone: bool) -> Option<&'static str> {
    let mut m = PROMPTS.try_lock().ok()?;
    let slot = &mut m.pole;
    if slot.ptr == 0 || !slot.visible {
        return None;
    }
    match row.why {
        0 => {
            note_won(slot);
            None
        }
        3 | 36 => win_button(slot, looks),
        _ => help_own_row(slot, row, looks, alone).then_some("with nobody focused it is drawn without the game's checks from now on (type 18)"),
    }
}
fn help_own_row(slot: &mut PromptSlot, row: Row, looks: u8, alone: bool) -> bool {
    if slot.ptr == 0
        || !slot.visible
        || slot.always
        || !alone
        || looks < LOOKS_BEFORE_ALWAYS
        || matches!(row.why, 0 | 3 | 36)
        || mission_flag() != Some(false)
    {
        return false;
    }
    slot.always = true;
    unsafe { set_type(slot.ptr, TYPE_ALWAYS, true) };
    true
}

/// Whether the game draws focus row `i` now. `None` when that cannot be told.
pub fn focus_drawn(i: usize) -> Option<bool> {
    let m = PROMPTS.try_lock().ok()?;
    let row = focus_row(&m.focus[i]);
    Some(row.on && row.why == 0)
}

/// Focus row `i` was not drawn. Tells the game to pass over the control's state if that is why, or, when that
/// did not help for `looks` looks, over everything. Says which, when something changed.
pub fn help_focus_row(i: usize, row: Row, looks: u8) -> Option<&'static str> {
    let mut m = PROMPTS.try_lock().ok()?;
    let slot = &mut m.focus[i];
    if slot.ptr == 0 || !slot.visible {
        return None;
    }
    if row.why == 0 {
        note_won(slot);
        return None;
    }
    if i < 2 && crate::focus::direct() && matches!(row.why, 3 | 36) {
        return win_button(slot, looks);
    }
    if row.types & 1 << TYPE_NO_CONTROL_CHECK == 0 {
        // Only for a control that is off. Any other reason is the game's own.
        if !matches!(row.why, 12 | 13 | 39) {
            return None;
        }
        unsafe { set_type(slot.ptr, TYPE_NO_CONTROL_CHECK, true) };
        return Some("its control's state is not looked at any more (type 17)");
    }
    if looks < LOOKS_BEFORE_ALWAYS || slot.always || mission_flag() != Some(false) {
        return None;
    }
    slot.always = true;
    unsafe { set_type(slot.ptr, TYPE_ALWAYS, true) };
    Some("from now on it is drawn without the game's checks while it is on offer (type 18)")
}

/// The text of a prompt, for the log.
fn text_of(prompt: usize) -> String {
    let at = prompt + UIPROMPT_TEXT_OFF;
    // Short ones are kept in place, and the last byte says so.
    let inline = unsafe { rd::<u8>(at + 0xF) }.is_some_and(|b| b & 0x80 != 0);
    let from = if inline { at } else { unsafe { rd::<usize>(at) }.unwrap_or(0) };
    if !is_valid_ptr(from) {
        return "?".to_owned();
    }
    (0..if inline { 15 } else { 48 })
        .map_while(|i| unsafe { rd::<u8>(from + i) }.filter(|&b| b != 0))
        .map(|b| if (0x20..0x7F).contains(&b) { b as char } else { '.' })
        .collect()
}

/// Writes down the game's options that are drawn, or that lost their button, `why`. At most `RIVAL_LINES` a session.
fn log_others(base: usize, ours: usize, when: &str, why: &[u8]) {
    const RIVAL_LINES: u32 = 30;
    static LINES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let Some(sys) = get_prompt_system(base) else { return };
    let list = unsafe { rd::<usize>(sys + PROMPT_SYSTEM_LIST_OFF) }.unwrap_or(0);
    let count = unsafe { rd::<u16>(sys + PROMPT_SYSTEM_COUNT_OFF) }.unwrap_or(0).min(256) as usize;
    if !is_valid_ptr(list) {
        return;
    }
    for i in 0..count {
        let Some(p) = unsafe { rd::<usize>(list + i * 8) }.filter(|&p| is_valid_ptr(p) && p != ours) else { continue };
        let on = unsafe { rd::<u64>(p + UIPROMPT_FLAGS_OFF) }.is_some_and(|f| f & 1 << FLAG_VISIBLE != 0);
        let reason = unsafe { rd::<u8>(p + UIPROMPT_HIDDEN_WHY_OFF) }.unwrap_or(0xFF);
        if !on || !why.contains(&reason) || LINES.fetch_add(1, Ordering::Relaxed) >= RIVAL_LINES {
            continue;
        }
        tracing::info!(
            "intimacy/prompt: {when}: '{}' control={:#x} score={:.1} reason={reason}",
            text_of(p),
            unsafe { rd::<u16>(p + UIPROMPT_CONTROLS_OFF) }.unwrap_or(0),
            unsafe { rd::<f32>(p + UIPROMPT_SCORE_OFF) }.unwrap_or(0.0),
        );
    }
}

fn note_won(slot: &mut PromptSlot) {
    if slot.first != 0 && !slot.won {
        slot.won = true;
        log_others(BASE.load(Ordering::Acquire), slot.ptr, "gave its button to a row of the mod", &[3, 36]);
    }
}

/// Has the game decide on the buttons again.
unsafe fn decide_again(prompt: usize) {
    unsafe {
        let rt = (prompt + UIPROMPT_RUNTIME_FLAGS_OFF) as *mut u8;
        std::ptr::write_volatile(rt, std::ptr::read_volatile(rt) | UIPROMPT_RUNTIME_FLAG_DIRTY_BUCKETS);
        *((prompt + UIPROMPT_DIRTY_OFF) as *mut u8) |= 2;
    }
}

/// Another prompt has the row's button. It goes first from now on; if that is not enough, with the other control that
/// is on the same key. Says what was done.
fn win_button(slot: &mut PromptSlot, looks: u8) -> Option<&'static str> {
    let base = BASE.load(Ordering::Acquire);
    match slot.first {
        0 => log_others(base, slot.ptr, "on screen with a row that lost its button", &[0]),
        1 | 2 if looks >= 3 => {}
        _ => return None,
    }
    slot.first += 1;
    let button = slot.last_pad_bind.map_or(0, |b| b.button);
    let names = pad_btn_input_candidates(button);
    unsafe {
        set_type(slot.ptr, TYPE_NO_CONTROL_CHECK, true);
        std::ptr::write_volatile((slot.ptr + UIPROMPT_SCORE_OFF) as *mut f32, SCORE_FIRST);
        if slot.first == 2
            && let Some((_, id, flag)) = names.get(1..).and_then(|n| resolve_control_by_names(base, n))
        {
            let entry = (slot.ptr + UIPROMPT_CONTROLS_OFF) as *mut u8;
            std::ptr::write_unaligned(entry as *mut u16, id);
            *entry.add(2) = flag;
        }
        decide_again(slot.ptr);
    }
    Some(match slot.first {
        1 => "another option had its button: from now on the row goes first",
        2 => "still not drawn: the other control on the same key is tried",
        _ => "GIVEN UP: its key cannot be won here, choose another one in VISF Settings",
    })
}

/// The five rows inside a car: whether each is drawn, and its key down.
pub const CAR_BUTTONS: [u32; 5] = [gamepad::BTN_X, gamepad::BTN_B, gamepad::BTN_X, gamepad::BTN_A, gamepad::BTN_B];

/// Gives a prompt the game's own hold mode. False: it has the usual one, without a ring.
unsafe fn give_ring(base: usize, prompt: usize, ms: u32) -> bool {
    if !crate::rva::hold_mode_ok() {
        return false;
    }
    let hold: unsafe extern "win64" fn(usize, u32) = unsafe { std::mem::transmute(base + crate::rva::RVA_PROMPT_HOLD_MODE) };
    unsafe { hold(prompt, ms) };
    let mode = unsafe { rd::<usize>(prompt + UIPROMPT_MODE_OFF) }.filter(|&m| is_valid_ptr(m));
    let ok = mode.is_some_and(|m| unsafe {
        rd::<usize>(m) == Some(base + VT_HOLD_MODE) && rd::<u32>(m + HOLD_MODE_MS_OFF) == Some(ms)
    });
    if !ok {
        let std_mode: unsafe extern "win64" fn(usize) = unsafe { std::mem::transmute(base + RVA_UIPROMPT_SET_STD_MODE) };
        unsafe { std_mode(prompt) };
    }
    ok
}

/// Fork: shows the rows inside a parked car. The first two are held for `hold_ms`. As `set_focus_prompts`.
pub fn set_car_rows(want: [Option<&str>; 5], hold_ms: u32) -> Option<[Row; 5]> {
    let base = BASE.load(Ordering::Acquire);
    let mut mgr = PROMPTS.try_lock().ok()?;
    if base != 0 && (want.iter().any(|w| w.is_some()) && ensure_initialized(&mut mgr, base) || mgr.car.iter().any(|s| s.visible)) {
        for (i, want) in want.into_iter().enumerate() {
            let slot = &mut mgr.car[i];
            if slot.ptr == 0 {
                let (Some(text), Some(sys)) = (want, get_prompt_system(base)) else { continue };
                let button = CAR_BUTTONS[i];
                let Some(control) = (unsafe { resolve_control_by_names(base, pad_btn_input_candidates(button)) }) else { continue };
                slot.ptr = unsafe { register_slot(base, sys, PROMPT_ID_CAR_ROWS[i], control, text, Some(i as i32), &[], &[], false) };
                slot.last_pad_bind = Some(PadBind::single(button));
                if slot.ptr != 0 && i < 2 {
                    slot.ring = unsafe { give_ring(base, slot.ptr, hold_ms) };
                    if slot.ring {
                        tracing::info!("intimacy/car: the ring round the key fills in {hold_ms} ms");
                    } else {
                        tracing::warn!("intimacy/car: no ring round the key: the game's hold mode is not the expected one");
                    }
                }
            }
            if want.is_some() && !slot.visible {
                empty_ring(slot);
            }
            apply_slot(base, slot, want);
        }
    }
    Some([0, 1, 2, 3, 4].map(|i| focus_row(&mgr.car[i])))
}

fn empty_ring(slot: &PromptSlot) {
    let Some(mode) = slot.ring.then(|| unsafe { rd::<usize>(slot.ptr + UIPROMPT_MODE_OFF) }).flatten().filter(|&m| is_valid_ptr(m)) else {
        return;
    };
    unsafe {
        std::ptr::write_volatile((mode + HOLD_MODE_STATE_OFF) as *mut u32, 0);
        std::ptr::write_volatile((mode + HOLD_MODE_SINCE_OFF) as *mut u64, 0);
        std::ptr::write_volatile((mode + STD_MODE_PROGRESS_OFF) as *mut f32, 0.0);
        *((slot.ptr + UIPROMPT_DIRTY_OFF) as *mut u8) |= 2;
    }
}

/// Let go too soon: the ring is empty at once instead of running back.
pub fn car_row_let_go(i: usize) {
    if let Ok(m) = PROMPTS.try_lock() {
        empty_ring(&m.car[i]);
    }
}

/// `(drawn, its key down)` for each row inside the car. `None` when that cannot be told now.
pub fn car_rows_now() -> Option<[(bool, bool); 5]> {
    let m = PROMPTS.try_lock().ok()?;
    Some([0, 1, 2, 3, 4].map(|i| {
        let row = focus_row(&m.car[i]);
        let mode = if row.on { unsafe { rd::<usize>(m.car[i].ptr + UIPROMPT_MODE_OFF) }.filter(|&p| is_valid_ptr(p)) } else { None };
        // Only the key itself: a ring that fills or empties is no press.
        let down = mode.and_then(|p| unsafe { rd::<u8>(p + STD_MODE_PRESSED_BITS_OFF) }).is_some_and(|b| b & 1 != 0);
        (row.on && row.why == 0, down)
    }))
}

/// As `help_focus_row`, for row `i` inside the car.
pub fn help_car_row(i: usize, row: Row, looks: u8) -> Option<&'static str> {
    let mut m = PROMPTS.try_lock().ok()?;
    let slot = &mut m.car[i];
    if slot.ptr == 0 || !slot.visible {
        return None;
    }
    match row.why {
        0 => note_won(slot),
        3 | 36 => return win_button(slot, looks),
        12 | 13 | 39 if row.types & 1 << TYPE_NO_CONTROL_CHECK == 0 => {
            unsafe { set_type(slot.ptr, TYPE_NO_CONTROL_CHECK, true) };
            return Some("its control's state is not looked at any more (type 17)");
        }
        _ => {}
    }
    None
}

/// Fork: shows the answers of a talk on `buttons`, or hides them. The two devices have rows of their own, so an icon is
/// never changed under a row that is on screen. `None` when the prompt lock was busy, else whether any row is asked for.
/// Must be called under `RVA_NATIVES_LOCK`.
pub fn set_talk_rows(want: Option<([&str; 3], [u32; 3], bool)>) -> Option<bool> {
    let base = BASE.load(Ordering::Acquire);
    let mut mgr = PROMPTS.try_lock().ok()?;
    if base == 0 || want.is_none() && mgr.talk.iter().all(|s| !s.visible) || want.is_some() && !ensure_initialized(&mut mgr, base) {
        return Some(false);
    }
    for i in 0..6 {
        let slot = &mut mgr.talk[i];
        let row = want.filter(|w| w.2 == (i >= 3)).map(|(texts, buttons, _)| (texts[i % 3], buttons[i % 3]));
        if let Some((text, button)) = row
            && slot.ptr == 0
            && button != 0
            && let Some(sys) = get_prompt_system(base)
            && let Some(control) = unsafe { resolve_control_by_names(base, pad_btn_input_candidates(button)) }
        {
            // As the rows on whoever he focuses: he may still hold the aim.
            let order = Some((i % 3) as i32);
            slot.ptr = unsafe { register_slot(base, sys, PROMPT_ID_TALK[i], control, text, order, &FLAGS_LOCK_ON, &[TYPE_NO_CONTROL_CHECK], false) };
            slot.last_pad_bind = Some(PadBind::single(button));
        }
        // With another button by now, its icon would be wrong.
        let row = row.filter(|&(_, b)| b != 0 && slot.last_pad_bind == Some(PadBind::single(b)));
        if row.is_some() && !slot.visible && slot.ptr != 0 {
            unsafe { ((slot.ptr + UIPROMPT_HIDDEN_WHY_OFF) as *mut u8).write_volatile(WHY_NOT_SAID) };
        }
        apply_slot(base, slot, row.map(|r| r.0));
    }
    Some(mgr.talk.iter().any(|s| s.visible && s.ptr != 0))
}

/// `(what the game says of it, its key down)` for each answer of the talk. `None` when that cannot be told now.
pub fn talk_rows_now(pad: bool) -> Option<[(Row, bool); 3]> {
    let m = PROMPTS.try_lock().ok()?;
    Some([0, 1, 2].map(|i| {
        let slot = &m.talk[i + if pad { 3 } else { 0 }];
        let row = focus_row(slot);
        let mode = if row.on { unsafe { rd::<usize>(slot.ptr + UIPROMPT_MODE_OFF) }.filter(|&p| is_valid_ptr(p)) } else { None };
        (row, mode.and_then(|p| unsafe { rd::<u8>(p + STD_MODE_PRESSED_BITS_OFF) }).is_some_and(|b| b & 1 != 0))
    }))
}

/// As `help_car_row`, for answer `i` of the talk.
pub fn help_talk_row(i: usize, pad: bool, row: Row, looks: u8) -> Option<&'static str> {
    let mut m = PROMPTS.try_lock().ok()?;
    let slot = &mut m.talk[i + if pad { 3 } else { 0 }];
    if slot.ptr == 0 || !slot.visible {
        return None;
    }
    match row.why {
        0 => note_won(slot),
        3 | 36 => return win_button(slot, looks),
        _ => {}
    }
    None
}

/// Takes `TYPE_ALWAYS` off at once, from any thread: only memory of the prompt's own is written. The script
/// thread, which may be standing still in a menu, takes the rows away when it runs again.
pub fn focus_rows_yield() {
    let Ok(m) = PROMPTS.try_lock() else { return };
    for slot in m.focus.iter().chain([&m.twerk, &m.pole]).filter(|s| s.ptr != 0 && s.always) {
        unsafe { set_type(slot.ptr, TYPE_ALWAYS, false) };
    }
}

/// The first row's button. The others are read from the keyboard or the controller alone.
pub fn poll_focus_triggered() -> bool {
    PROMPTS.try_lock().is_ok_and(|mut m| poll_slot_triggered(&mut m.focus[0], "Focus", false, None))
}

/// A press only counts after the button has been seen up.
pub fn reset_focus_latch() {
    if let Ok(mut m) = PROMPTS.try_lock() {
        m.focus[0].prev_pressed = false;
        m.focus[0].armed_release = false;
    }
}

/// Fork, tests only: the prompt side of the simulated game.
#[cfg(test)]
pub mod sim_prompts {
    use super::*;

    extern "win64" fn alloc(n: usize) -> usize {
        crate::sim::mem(n)
    }
    extern "win64" fn lookup(_map: usize, out: *mut [u8; 4], hash: u32) {
        let id = (hash as u16) | 1;
        unsafe { *out = [id as u8, (id >> 8) as u8, 1, 0] };
    }

    /// As the game keeps them.
    extern "win64" fn set_flag(p: usize, bit: u32, on: u8) {
        unsafe {
            let f = (p + UIPROMPT_FLAGS_OFF) as *mut u64;
            *f = if on != 0 { *f | 1 << bit } else { *f & !(1 << bit) };
        }
    }
    extern "win64" fn add_control(p: usize, id: u16, flag: u8) -> u32 {
        unsafe {
            crate::sim::put(p + UIPROMPT_CONTROLS_OFF, [id, u16::from(flag)]);
            crate::sim::put(p + UIPROMPT_CONTROL_COUNT_OFF, 1i32);
        }
        0
    }
    /// What each prompt was like when it was registered: `(address, flags, control)`.
    pub static REGISTERED: Mutex<Vec<(usize, u64, u16)>> = Mutex::new(Vec::new());
    extern "win64" fn register(_sys: usize, p: usize) {
        let now = unsafe { ((p + UIPROMPT_FLAGS_OFF) as *const u64).read() };
        let control = unsafe { ((p + UIPROMPT_CONTROLS_OFF) as *const u16).read() };
        REGISTERED.lock().unwrap().push((p, now, control));
        BORN_SCORES.lock().unwrap().push((p, unsafe { ((p + UIPROMPT_SCORE_OFF) as *const f32).read() }));
        BORN_TYPES.lock().unwrap().push((p, unsafe { ((p + UIPROMPT_TYPES_OFF) as *const u32).read() }));
    }

    /// What the game was given to write, for each prompt: its last text.
    static GIVEN: Mutex<Vec<(usize, String)>> = Mutex::new(Vec::new());
    extern "win64" fn set_text(at: usize, t: *const i8) -> u8 {
        let t = unsafe { std::ffi::CStr::from_ptr(t) }.to_str().unwrap().to_owned();
        let mut l = GIVEN.lock().unwrap();
        l.retain(|g| g.0 != at - UIPROMPT_TEXT_OFF);
        l.push((at - UIPROMPT_TEXT_OFF, t));
        1
    }
    /// The texts of Lucia's options on screen, as the player reads them.
    pub fn escort_read() -> Vec<String> {
        let m = PROMPTS.lock().unwrap();
        let l = GIVEN.lock().unwrap();
        m.slots[6..9].iter().filter(|s| s.visible).map(|s| l.iter().find(|g| g.0 == s.ptr).unwrap().1.clone()).collect()
    }

    pub fn install() {
        crate::sim::plant(RVA_UIPROMPT_SET_TEXT_CSTR, set_text as usize);
        crate::sim::plant(RVA_UIPROMPT_SET_FLAG, set_flag as usize);
        crate::sim::plant(RVA_UIPROMPT_ADD_CONTROL, add_control as usize);
        crate::sim::plant(RVA_UIPROMPT_REGISTER, register as usize);
        crate::sim::plant(RVA_RAGE_ALLOC, alloc as usize);
        crate::sim::plant(RVA_CONTROL_HASH_TO_INPUT, lookup as usize);
        let sys = crate::sim::mem(0x1000);
        unsafe {
            crate::sim::put(sys + 0xE8, 1u8);
            crate::sim::put(BASE.load(Ordering::Relaxed) + RVA_PROMPT_SYSTEM_PTR, sys);
        }
    }

    pub fn scene_texts() -> Vec<String> {
        let m = PROMPTS.lock().unwrap();
        m.scene.iter().filter(|s| s.visible).map(|s| s.last_text.clone()).collect()
    }

    /// Scene prompts that share a control in memory, or any of the other ten that are on screen.
    pub fn clashes() -> usize {
        let m = PROMPTS.lock().unwrap();
        let ctl: Vec<u32> = m
            .scene
            .iter()
            .filter(|s| s.visible)
            .map(|s| unsafe { *((s.ptr + UIPROMPT_CONTROLS_OFF) as *const u32) })
            .collect();
        let same = (0..ctl.len()).filter(|&i| ctl[..i].contains(&ctl[i])).count();
        same + m.slots.iter().filter(|s| s.visible).count()
    }

    /// The focus rows on screen: text and control.
    pub fn focus() -> Vec<(String, u16)> {
        let m = PROMPTS.lock().unwrap();
        m.focus.iter().filter(|s| s.visible).map(|s| (s.last_text.clone(), focus_row(s).control)).collect()
    }
    /// The game does not draw row `i`, for reason `why`.
    pub fn hide_focus(i: usize, why: u8) {
        let m = PROMPTS.lock().unwrap();
        unsafe { crate::sim::put(m.focus[i].ptr + UIPROMPT_HIDDEN_WHY_OFF, why) };
    }
    pub fn focus_at_birth(i: usize) -> (u64, u16) {
        let p = PROMPTS.lock().unwrap().focus[i].ptr;
        REGISTERED.lock().unwrap().iter().find(|r| r.0 == p).map(|r| (r.1, r.2)).unwrap()
    }

    pub fn focus_types(i: usize) -> u32 {
        let m = PROMPTS.lock().unwrap();
        unsafe { rd::<u32>(m.focus[i].ptr + UIPROMPT_TYPES_OFF) }.unwrap()
    }
    /// The type each prompt had when it was registered.
    pub fn types_at_birth(i: usize) -> u32 {
        let p = PROMPTS.lock().unwrap().focus[i].ptr;
        BORN_TYPES.lock().unwrap().iter().find(|r| r.0 == p).map(|r| r.1).unwrap()
    }
    static BORN_TYPES: Mutex<Vec<(usize, u32)>> = Mutex::new(Vec::new());

    pub fn focus_created() -> bool {
        PROMPTS.lock().unwrap().focus.iter().any(|s| s.ptr != 0)
    }

    /// Of the ten others, those on screen.
    pub fn others() -> Vec<String> {
        PROMPTS.lock().unwrap().slots.iter().filter(|s| s.visible).map(|s| s.last_text.clone()).collect()
    }

    /// The control `button` is drawn with.
    pub fn control_of(button: u32) -> u16 {
        (joaat(pad_btn_input_candidates(button)[0]) as u16) | 1
    }

    pub fn press_focus(down: bool) {
        let m = PROMPTS.lock().unwrap();
        unsafe {
            if rd::<usize>(m.focus[0].ptr + UIPROMPT_MODE_OFF).unwrap_or(0) == 0 {
                crate::sim::put(m.focus[0].ptr + UIPROMPT_MODE_OFF, crate::sim::mem(0x100));
            }
            let mode = rd::<usize>(m.focus[0].ptr + UIPROMPT_MODE_OFF).unwrap();
            crate::sim::put(mode + STD_MODE_PRESSED_BITS_OFF, u8::from(down));
        }
    }

    pub fn focus_score(i: usize) -> f32 {
        let m = PROMPTS.lock().unwrap();
        unsafe { rd::<f32>(m.focus[i].ptr + UIPROMPT_SCORE_OFF) }.unwrap()
    }

    pub fn car() -> Vec<String> {
        PROMPTS.lock().unwrap().car.iter().filter(|s| s.visible).map(|s| s.last_text.clone()).collect()
    }
    pub fn car_controls() -> Vec<u16> {
        PROMPTS.lock().unwrap().car.iter().filter(|s| s.visible).map(|s| focus_row(s).control).collect()
    }
    pub fn hide_car(i: usize, why: u8) {
        let m = PROMPTS.lock().unwrap();
        unsafe { crate::sim::put(m.car[i].ptr + UIPROMPT_HIDDEN_WHY_OFF, why) };
    }
    fn mode_of(p: usize) -> usize {
        unsafe {
            if rd::<usize>(p + UIPROMPT_MODE_OFF).unwrap_or(0) == 0 {
                crate::sim::put(p + UIPROMPT_MODE_OFF, crate::sim::mem(0x100));
            }
            rd::<usize>(p + UIPROMPT_MODE_OFF).unwrap()
        }
    }
    /// The buttons that are down now: every row on one of them sees it, on screen or not.
    pub fn hold_buttons(buttons: &[u32]) {
        let m = PROMPTS.lock().unwrap();
        for (slot, button) in m.car.iter().zip(CAR_BUTTONS).filter(|(s, _)| s.ptr != 0) {
            unsafe { crate::sim::put(mode_of(slot.ptr) + STD_MODE_PRESSED_BITS_OFF, u8::from(buttons.contains(&button))) };
        }
    }
    /// The game's hold mode for row `i`: state and how full the ring is, put there or read.
    pub fn ring(i: usize, set: Option<(u32, f32)>) -> Option<(u32, f32)> {
        let m = PROMPTS.lock().unwrap();
        let mode = m.car[i].ring.then(|| mode_of(m.car[i].ptr))?;
        unsafe {
            if let Some((state, full)) = set {
                crate::sim::put(mode + HOLD_MODE_STATE_OFF, state);
                crate::sim::put(mode + STD_MODE_PROGRESS_OFF, full);
            }
            Some((rd(mode + HOLD_MODE_STATE_OFF)?, rd(mode + STD_MODE_PROGRESS_OFF)?))
        }
    }
    extern "win64" fn hold_mode(p: usize, ms: u32) {
        let mode = crate::sim::mem(0x100);
        unsafe {
            crate::sim::put(mode, BASE.load(Ordering::Relaxed) + VT_HOLD_MODE);
            crate::sim::put(mode + HOLD_MODE_MS_OFF, ms);
            crate::sim::put(p + UIPROMPT_MODE_OFF, mode);
        }
    }
    /// The next time they are made again.
    pub fn forget_car() {
        for s in &mut PROMPTS.lock().unwrap().car {
            (s.ptr, s.visible, s.ring) = (0, false, false);
        }
    }
    pub fn install_hold_mode() {
        crate::sim::plant(crate::rva::RVA_PROMPT_HOLD_MODE, hold_mode as *const () as usize);
    }

    /// The answers of a talk that are asked for: text and control.
    pub fn talk() -> Vec<(String, u16)> {
        let m = PROMPTS.lock().unwrap();
        m.talk.iter().filter(|s| s.visible && s.ptr != 0).map(|s| (s.last_text.clone(), focus_row(s).control)).collect()
    }
    /// The game decides on the talk's rows: `why` 0 is drawn.
    pub fn decide_talk(why: u8) {
        let m = PROMPTS.lock().unwrap();
        for s in m.talk.iter().filter(|s| s.visible && s.ptr != 0) {
            unsafe { crate::sim::put(s.ptr + UIPROMPT_HIDDEN_WHY_OFF, why) };
        }
    }
    /// The key of answer `i` of the talk, as the game sees it.
    pub fn press_talk(i: usize, down: bool) {
        let m = PROMPTS.lock().unwrap();
        for s in [&m.talk[i], &m.talk[i + 3]].into_iter().filter(|s| s.ptr != 0) {
            unsafe { crate::sim::put(mode_of(s.ptr) + STD_MODE_PRESSED_BITS_OFF, u8::from(down)) };
        }
    }

    /// The game draws the rows of the dances, or does not for this reason.
    pub fn decide_escort(why: u8) {
        for s in PROMPTS.lock().unwrap().slots[6..9].iter().filter(|s| s.ptr != 0) {
            unsafe { crate::sim::put(s.ptr + UIPROMPT_HIDDEN_WHY_OFF, why) };
        }
    }
    /// The row about moving her: text and control.
    pub fn move_row() -> Option<(String, u16)> {
        let m = PROMPTS.lock().unwrap();
        (m.moves.visible && m.moves.ptr != 0).then(|| (m.moves.last_text.clone(), focus_row(&m.moves).control))
    }
    pub fn hide_move_row(why: u8) {
        unsafe { crate::sim::put(PROMPTS.lock().unwrap().moves.ptr + UIPROMPT_HIDDEN_WHY_OFF, why) };
    }

    /// "Hide" in a car when it is asked for: text, its controls, and the score with which it would take a button.
    pub fn hide() -> Option<(String, Vec<u16>, f32)> {
        let m = PROMPTS.lock().unwrap();
        let s = &m.hide;
        let control = |i: usize| unsafe { rd::<u16>(s.ptr + UIPROMPT_CONTROLS_OFF + i * 4) }.unwrap();
        (s.visible && s.ptr != 0).then(|| {
            let n = unsafe { rd::<i32>(s.ptr + UIPROMPT_CONTROL_COUNT_OFF) }.unwrap() as usize;
            (s.last_text.clone(), (0..n).map(control).collect(), unsafe { rd(s.ptr + UIPROMPT_SCORE_OFF) }.unwrap())
        })
    }

    /// "Twerk" when it is asked for: text and control.
    pub fn twerk() -> Option<(String, u16)> {
        let m = PROMPTS.lock().unwrap();
        (m.twerk.visible && m.twerk.ptr != 0).then(|| (m.twerk.last_text.clone(), focus_row(&m.twerk).control))
    }
    /// "Dance on Pole" on the aim, in the same way.
    pub fn pole() -> Option<(String, u16)> {
        let m = PROMPTS.lock().unwrap();
        (m.pole.visible && m.pole.ptr != 0).then(|| (m.pole.last_text.clone(), focus_row(&m.pole).control))
    }
    pub fn hide_pole(why: u8) {
        unsafe { crate::sim::put(PROMPTS.lock().unwrap().pole.ptr + UIPROMPT_HIDDEN_WHY_OFF, why) };
    }
    /// Another option on the button of "Dance on Pole", with this score, as the game decides (`0x006F_A050`): the lower one
    /// is not drawn, for reason 3. As there, it only decides again when somebody asks for it. True: the other one has it.
    pub fn rival_of_pole(score: f32) -> bool {
        static HAS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
        let m = PROMPTS.lock().unwrap();
        let p = m.pole.ptr;
        if p == 0 {
            return true;
        }
        unsafe {
            let rt: u8 = rd(p + UIPROMPT_RUNTIME_FLAGS_OFF).unwrap();
            if rt & UIPROMPT_RUNTIME_FLAG_DIRTY_BUCKETS != 0 {
                crate::sim::put(p + UIPROMPT_RUNTIME_FLAGS_OFF, rt & !UIPROMPT_RUNTIME_FLAG_DIRTY_BUCKETS);
                let on = rd::<u64>(p + UIPROMPT_FLAGS_OFF).unwrap() & 1 << FLAG_VISIBLE != 0;
                let ours = on && rd::<f32>(p + UIPROMPT_SCORE_OFF).unwrap() > score;
                crate::sim::put(p + UIPROMPT_HIDDEN_WHY_OFF, if ours { 0u8 } else { 3 });
                HAS.store(!ours, Ordering::Relaxed);
            }
        }
        HAS.load(Ordering::Relaxed)
    }
    /// The score each prompt had when it was registered.
    pub fn pole_score_at_birth() -> f32 {
        let p = PROMPTS.lock().unwrap().pole.ptr;
        BORN_SCORES.lock().unwrap().iter().find(|r| r.0 == p).map(|r| r.1).unwrap()
    }
    static BORN_SCORES: Mutex<Vec<(usize, f32)>> = Mutex::new(Vec::new());
    /// The score with which it would take a button, and whether it has an order of its own.
    pub fn pole_state() -> (f32, u8) {
        let p = PROMPTS.lock().unwrap().pole.ptr;
        unsafe { (rd(p + UIPROMPT_SCORE_OFF).unwrap(), rd(p + UIPROMPT_USE_EXPLICIT_ORDER_OFF).unwrap()) }
    }
    /// The first of the dance's own rows is pressed, or let go.
    pub fn press_escort(down: bool) {
        press_escort_row(0, down);
    }
    /// The game's list from now on: the prompts of the mod, `drawn` others, and `hidden` that are asked for and not drawn.
    /// `None`: it has none that can be read.
    pub fn game_list(others: Option<(usize, usize)>) {
        let sys = get_prompt_system(BASE.load(Ordering::Acquire)).unwrap();
        let Some((drawn, hidden)) = others else {
            unsafe { crate::sim::put(sys + PROMPT_SYSTEM_LIST_OFF, 0usize) };
            return;
        };
        let all: Vec<usize> = REGISTERED.lock().unwrap().iter().map(|r| r.0).collect();
        write_list(sys, all, drawn, hidden);
    }
    /// A list with `drawn` options in which there are none of the mod.
    pub fn strangers_list(drawn: usize) {
        write_list(get_prompt_system(BASE.load(Ordering::Acquire)).unwrap(), Vec::new(), drawn, 0);
    }
    fn write_list(sys: usize, mut all: Vec<usize>, drawn: usize, hidden: usize) {
        for i in 0..drawn + hidden {
            let p = crate::sim::mem(UIPROMPT_SIZE);
            unsafe {
                crate::sim::put(p + UIPROMPT_FLAGS_OFF, 1u64 << FLAG_VISIBLE);
                crate::sim::put(p + UIPROMPT_HIDDEN_WHY_OFF, if i < drawn { 0u8 } else { 3 });
            }
            all.push(p);
        }
        let list = crate::sim::mem(all.len() * 8);
        for (i, p) in all.iter().enumerate() {
            unsafe { crate::sim::put(list + i * 8, *p) };
        }
        unsafe {
            crate::sim::put(sys + PROMPT_SYSTEM_LIST_OFF, list);
            crate::sim::put(sys + PROMPT_SYSTEM_COUNT_OFF, all.len() as u16);
        }
    }

    /// The bit of the game for one of the three.
    pub fn press_escort_row(i: usize, down: bool) {
        let m = PROMPTS.lock().unwrap();
        let p = m.slots[6 + i].ptr;
        unsafe {
            if rd::<usize>(p + UIPROMPT_MODE_OFF).unwrap_or(0) == 0 {
                crate::sim::put(p + UIPROMPT_MODE_OFF, crate::sim::mem(0x80));
            }
            let mode = rd::<usize>(p + UIPROMPT_MODE_OFF).unwrap();
            crate::sim::put(mode + STD_MODE_PRESSED_BITS_OFF, u8::from(down));
        }
    }
    /// The game does not draw "Twerk", for reason `why`; 0: it does.
    pub fn hide_twerk(why: u8) {
        unsafe { crate::sim::put(PROMPTS.lock().unwrap().twerk.ptr + UIPROMPT_HIDDEN_WHY_OFF, why) };
    }
    /// Its flags and types, and the score with which it would take a button.
    pub fn twerk_state() -> (u64, u32, f32) {
        let p = PROMPTS.lock().unwrap().twerk.ptr;
        unsafe { (rd(p + UIPROMPT_FLAGS_OFF).unwrap(), rd(p + UIPROMPT_TYPES_OFF).unwrap(), rd(p + UIPROMPT_SCORE_OFF).unwrap()) }
    }

    /// "Remove" when it is on screen: text and control.
    pub fn remove() -> Option<(String, u16)> {
        let m = PROMPTS.lock().unwrap();
        m.remove.visible.then(|| (m.remove.last_text.clone(), focus_row(&m.remove).control))
    }
    /// An option of the game's own on Y.
    pub fn plant_other() -> usize {
        let p = crate::sim::mem(0x1000);
        unsafe { crate::sim::put(p + UIPROMPT_FLAGS_OFF, 1u64 << FLAG_VISIBLE) };
        p
    }
    /// The game gives Y to whichever goes first; `other` is on it with this score.
    pub fn decide_y(other: usize, score: f32) {
        let ours = PROMPTS.lock().unwrap().remove.ptr;
        let on = |p: usize| p != 0 && unsafe { rd::<u64>(p + UIPROMPT_FLAGS_OFF) }.unwrap() & 1 << FLAG_VISIBLE != 0;
        let we_win = on(ours) && unsafe { rd::<f32>(ours + UIPROMPT_SCORE_OFF) }.unwrap() > score;
        unsafe {
            crate::sim::put(other + UIPROMPT_HIDDEN_WHY_OFF, if we_win { 3u8 } else { 0 });
            if ours != 0 {
                crate::sim::put(ours + UIPROMPT_HIDDEN_WHY_OFF, if we_win { 0u8 } else { 3 });
            }
        }
    }
    pub fn why_of(p: usize) -> u8 {
        unsafe { rd(p + UIPROMPT_HIDDEN_WHY_OFF) }.unwrap()
    }
    pub fn remove_made() -> bool {
        PROMPTS.lock().unwrap().remove.ptr != 0
    }
    pub fn frontend_y() -> u16 {
        (joaat("INPUT_FRONTEND_Y") as u16) | 1
    }

    pub fn created() -> bool {
        PROMPTS.lock().unwrap().scene_created
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The dance's "Stop Dancing" and the club's "Clock Out" are the same row: 80 ms after the first the same press was
    /// the second. The game's bit falls while the row is hidden or changed, with the key still down.
    #[test]
    fn one_press_is_for_one_option() {
        use crate::sim::{self, input};
        sim::isolated("prompt::tests::one_press_is_for_one_option", || {
            sim_prompts::install();
            crate::keybinds::sim_vodka_icons();
            let ask = |i: usize, t: Option<&str>| assert!(set_escort_prompts(t.filter(|_| i == 0), t.filter(|_| i == 1), t.filter(|_| i == 2)));
            let poll = |i: usize| {
                let p = poll_escort_triggered();
                [p.0, p.1, p.2][i]
            };
            // What the device says, and what the game says of it.
            let set = |i: usize, (pad, key): (u32, i32), game: bool| {
                input::set(pad, key);
                sim_prompts::press_escort_row(i, game);
            };
            const UP: (u32, i32) = (0, 0);
            let keys = [(gamepad::BTN_Y, b'F'), (gamepad::BTN_X, b' '), (gamepad::BTN_B, b'R')];
            type Change = fn(&dyn Fn(Option<&str>));
            let changes: [(&str, Change); 4] = [
                ("another text", |ask| ask(Some("Clock Out"))),
                ("hidden and back with another", |ask| { ask(None); ask(Some("Clock Out")) }),
                ("hidden and back with the same", |ask| { ask(None); ask(Some("Stop Dancing")) }),
                ("another owner", |_| reset_escort_latches()),
            ];
            for (i, (button, key)) in keys.into_iter().enumerate() {
                for held in [(button, 0), (0, i32::from(key))] {
                    for (why, change) in changes {
                        let why = format!("row {i}, {held:?}, {why}");
                        ask(i, None);
                        ask(i, Some("Stop Dancing"));
                        set(i, UP, false);
                        assert!(!poll(i));
                        set(i, held, true);
                        assert!(poll(i), "{why}");
                        change(&|t| ask(i, t));
                        for game in [false, false, true, true, false, true] {
                            set(i, held, game);
                            assert!(!poll(i), "{why}: the same press again");
                        }
                        set(i, UP, false);
                        assert!(!poll(i), "{why}");
                        set(i, held, true);
                        assert!(poll(i), "{why}: a new press");
                        // A press that nobody had looked at yet when the row changed was for the one before too.
                        ask(i, Some("Stop Dancing"));
                        set(i, UP, false);
                        assert!(!poll(i));
                        set(i, held, true);
                        change(&|t| ask(i, t));
                        assert!(!poll(i), "{why}: not looked at yet");
                        set(i, UP, false);
                        assert!(!poll(i));
                        set(i, held, true);
                        assert!(poll(i), "{why}: a new press after that");
                        // Nor twice for the same one, when the game's bit only blinks.
                        for game in [false, true] {
                            set(i, held, game);
                            assert!(!poll(i), "{why}: blinks");
                        }
                    }
                }
            }
        });
    }

    #[test]
    fn prompt_params_is_16_byte_aligned() {
        assert_eq!(std::mem::align_of::<AlignedPromptParams>(), 16);
        assert!(std::mem::size_of::<AlignedPromptParams>() >= 0xB4);
    }

    #[test]
    fn prompt_ids_are_disjoint_from_burglary() {
        assert_ne!(PROMPT_ID_SPEND_TIME, PROMPT_ID_SEND_HOME);
        assert_ne!(PROMPT_ID_SPEND_TIME, PROMPT_ID_PHONE_BOOK);
        assert_ne!(PROMPT_ID_SEND_HOME, PROMPT_ID_PHONE_BOOK);
        assert_ne!(PROMPT_ID_FURNITURE, PROMPT_ID_SPEND_TIME);
        assert_ne!(PROMPT_ID_FURNITURE, PROMPT_ID_SEND_HOME);
        assert_ne!(PROMPT_ID_FURNITURE, PROMPT_ID_PHONE_BOOK);
        assert_ne!(PROMPT_ID_CAR_PRIMARY, PROMPT_ID_FURNITURE);
        assert_ne!(PROMPT_ID_CAR_PRIMARY, PROMPT_ID_SPEND_TIME);
        assert_ne!(PROMPT_ID_CAR_PRIMARY, PROMPT_ID_SEND_HOME);
        assert_ne!(PROMPT_ID_CAR_SECONDARY, PROMPT_ID_CAR_PRIMARY);
        assert_ne!(PROMPT_ID_CAR_SECONDARY, PROMPT_ID_FURNITURE);
        assert!(PROMPT_ID_SPEND_TIME > 0xBEBE_5000);
        assert!(PROMPT_ID_SEND_HOME > 0xBEBE_5000);
        assert!(PROMPT_ID_PHONE_BOOK > 0xBEBE_5000);
        assert!(PROMPT_ID_FURNITURE > 0xBEBE_5000);
        assert!(PROMPT_ID_CAR_PRIMARY > 0xBEBE_5000);
        assert!(PROMPT_ID_CAR_SECONDARY > 0xBEBE_5000);
    }

    #[test]
    fn prompt_latch_requires_release_before_firing_rising_edge() {
        let mut prev = false;
        let mut armed = false;
        // Button already held when prompt first appears (e.g. exiting car with F/Y) -> must not fire.
        assert!(!step_slot_latch(&mut prev, &mut armed, true));
        assert!(!armed);
        assert!(!step_slot_latch(&mut prev, &mut armed, true));
        // Release arms the latch.
        assert!(!step_slot_latch(&mut prev, &mut armed, false));
        assert!(armed);
        // Next fresh press fires once, held frame does not re-fire.
        assert!(step_slot_latch(&mut prev, &mut armed, true));
        assert!(!step_slot_latch(&mut prev, &mut armed, true));
        assert!(!step_slot_latch(&mut prev, &mut armed, false));
        assert!(step_slot_latch(&mut prev, &mut armed, true));
    }

    #[test]
    fn combo_slot_blocks_bare_y_release_lag_and_allows_kb_default() {
        // Exact live regression from `bbc-mods.log` line 385: `LB+Y` bound (`ctrl_count=2`),
        // controller tapped bare `Y` and released (`bits=0x2, progress=0.00, kb_active=false`).
        assert!(!eval_slot_down(2, 0x02, 0.0, false));
        // Bare `LB` alone (`bits=0x01`) must also never fire on controller.
        assert!(!eval_slot_down(2, 0x01, 0.0, false));
        // Full `LB+Y` combo (`bits=0x03` / `0x33`) fires cleanly on controller.
        assert!(eval_slot_down(2, 0x03, 1.0, false));
        assert!(eval_slot_down(2, 0x33, 1.0, false));
        // Default keyboard `F` / `Space` (`bits=0x02`, physical KB key active) still fires cleanly.
        assert!(eval_slot_down(2, 0x02, 0.0, true));
        // Single-control prompt (`ctrl_count=1`) fires on bit 0 or progress > 0.5.
        assert!(eval_slot_down(1, 0x01, 0.0, false));
        assert!(!eval_slot_down(1, 0x02, 0.0, false));
    }

    #[test]
    fn shared_physical_button_detection_enables_native_concurrent_slots_when_needed() {
        use gamepad::{BTN_LB, BTN_LT, BTN_RB, BTN_X, BTN_Y};

        // Disjoint pairs keep standard exclusive bucket behavior (slot mask = 0).
        assert!(!slots_share_physical_button(PadBind::NONE, PadBind::NONE));
        assert!(!slots_share_physical_button(PadBind::single(BTN_Y), PadBind::combo(BTN_LT, BTN_X)));
        assert!(!slots_share_physical_button(PadBind::combo(BTN_LB, BTN_Y), PadBind::combo(BTN_RB, BTN_X)));
        assert!(!slots_share_physical_button(PadBind::combo(BTN_LB, BTN_Y), PadBind::NONE));
        assert_eq!(control_slot_mask(0, false), 0);
        assert_eq!(control_slot_mask(1, false), 0);

        // Shared-modifier and shared-action pairs assign distinct native `0xC7A` slot masks (`1` & `2`).
        assert!(slots_share_physical_button(PadBind::combo(BTN_LB, BTN_Y), PadBind::combo(BTN_LB, BTN_X)));
        assert!(slots_share_physical_button(PadBind::combo(BTN_LT, BTN_Y), PadBind::combo(BTN_LT, BTN_X)));
        assert!(slots_share_physical_button(PadBind::combo(BTN_LT, BTN_Y), PadBind::single(BTN_Y)));
        assert!(slots_share_physical_button(PadBind::single(BTN_Y), PadBind::combo(BTN_LT, BTN_Y)));
        assert!(slots_share_physical_button(PadBind::combo(BTN_LB, BTN_Y), PadBind::combo(BTN_RB, BTN_Y)));
        assert!(slots_share_physical_button(PadBind::single(BTN_Y), PadBind::single(BTN_Y)));
        assert_eq!(control_slot_mask(0, true), 1);
        assert_eq!(control_slot_mask(1, true), 2);
        assert_eq!(control_slot_mask(2, true), 0);
    }
}
