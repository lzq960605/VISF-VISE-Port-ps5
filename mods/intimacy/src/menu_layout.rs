//! Fork: where each row of the mod goes in Pause > VISF Settings. The names and help texts of the rows are where they
//! are registered (`register_switches`).

use bbc_mods::switches::{Layout, Tabs};

/// `true` puts everything in one page with the same titles, in case the tabs do not work in some version of the game.
const ONE_PAGE: bool = false;

pub const LAYOUT: Layout = Layout { group: "Intimacy", tabs: TABS, one_page: ONE_PAGE, hidden: of_the_other_device, help: help_now };

/// The keybinds of the device that "Show" is not on, and what is not for the menu.
fn of_the_other_device(key: &str) -> bool {
    // Only so that it is saved: the player changes it in the car, with its key.
    if key == crate::car_hide::KEY {
        return true;
    }
    if crate::device_view_get() == 0 {
        key.starts_with("intimacy.pad_") || key == "intimacy.controller_swap"
    } else {
        key.starts_with("intimacy.key_")
    }
}

/// The help texts that name keys: with the ones set now, of the device used last.
fn help_now(key: &str) -> Option<String> {
    use crate::keybinds::{Action, PadAction};
    let kbm = crate::is_kbm_input_active();
    let binds = crate::keybinds::current();
    let name = |a: Action, p: PadAction| {
        let name = if kbm { binds.get(a).format_ini().replace(", ", " or ") } else { binds.get_pad(p).format_display() };
        if name == "None" { "not set".to_owned() } else { name }
    };
    Some(match key {
        "intimacy.enabled" => format!(
            "Turns the whole mod on or off. {}: start a scene at once with whoever is close. {}: end it. Change them in Keybinds.",
            name(Action::QuickStart, PadAction::QuickStart),
            name(Action::EndScene, PadAction::EndScene),
        ),
        "intimacy.escort_dance" => {
            // What the code really looks at: the first key, or the usual button if the file has one a row cannot have.
            let keys = if kbm {
                [Action::FocusUse, Action::FocusSecond].map(|a| binds.get(a).0.format_ini())
            } else {
                let [first, second, _] = crate::keybinds::focus_pad_buttons();
                [first, second].map(|b| crate::keybinds::pad_btn_to_display_name(b).to_owned())
            };
            let twerk = name(Action::Twerk, PadAction::Twerk);
            let [focus, pole] = keys.map(|k| if k == "None" { "not set".to_owned() } else { k });
            format!("Lucia, Mandy and Vicki can dance on stripper poles, and twerk anywhere on foot, with empty hands and outside missions. Twerk: {twerk}, or hold aim and press {focus}. Next to a pole: hold aim and press {pole}.")
        }
        "intimacy.erect_pose" => format!(
            "Pose Jason's embedded MH_C_PenisBase..Tip bones upright during active scenes. {}: angle up. {}: angle down.",
            name(Action::ErectUp, PadAction::ErectUp),
            name(Action::ErectDown, PadAction::ErectDown),
        ),
        crate::climax_fluid_probe::KEY => {
            let key = binds.get(Action::Fluid);
            let shortcut = if key.is_none() { "not set".to_owned() } else { key.format_ini().replace(", ", " or ") };
            format!("Hold the shortcut to emit fluid from the tip on male characters during scenes. On by default. Keyboard shortcut: {shortcut}. Controller: {}. Change either in Keybinds.", binds.get_pad(PadAction::Fluid).format_display())
        }
        "intimacy.pad_reset_pos" => {
            let bind = binds.get_pad(PadAction::ResetPos).format_display();
            let bind = if bind == "None" { "not set".to_owned() } else { bind };
            format!("Puts whoever you are moving back in place, and deletes the position saved for them in that animation. Controller: {bind}.")
        }
        "intimacy.scene_camera" => format!(
            "Change between Free Orbit, Jason POV, Mandy POV and Close-Up cameras during scenes. Key: {}.",
            name(Action::CycleCamera, PadAction::CycleCamera),
        ),
        _ => return None,
    })
}

const TABS: Tabs = &[
    (
        "General",
        &[
            (
                "MOD",
                &[
                    "intimacy.enabled",
                    crate::lang::KEY,
                    "intimacy.pause_menu",
                ],
            ),
            (
                "CONTROLLER FEEDBACK",
                &[
                    "intimacy.rumble_level",
                    "intimacy.ds_haptics",
                    "intimacy.ds_triggers",
                ],
            ),
        ],
    ),
    (
        "Dates",
        &[
            (
                "FLIRTING",
                &[
                    "intimacy.flirt",
                    "intimacy.flirt_difficulty",
                    "intimacy.flirt_hold",
                    "intimacy.street_follow",
                    "intimacy.talk_text_size",
                ],
            ),
            (
                "WHEN YOU AIM AT SOMEONE",
                &[
                    "intimacy.focus_prompts",
                    "intimacy.focus_direct",
                ],
            ),
            (
                "AT HOME",
                &[
                    "intimacy.partner_prompts",
                    "intimacy.safehouse_interactions",
                ],
            ),
            (
                "COMPANIONS",
                &[
                    "intimacy.modal_names",
                    "intimacy.dismiss_all_followers",
                ],
            ),
        ],
    ),
    (
        "Jobs",
        &[
            (
                "LUCIA'S JOBS",
                &[
                    "intimacy.escort_dance",
                    "intimacy.escort_solicit",
                    "intimacy.strip_club_job",
                    "intimacy.lucia_fappages_mode",
                ],
            ),
        ],
    ),
    (
        "Phone",
        &[
            (
                "CONTACTS",
                &[
                    "intimacy.strangers",
                ],
            ),
            (
                "NOTICES",
                &[
                    "intimacy.phone_notices",
                    "intimacy.contact_texts",
                ],
            ),
            (
                "PICTURES",
                &[
                    "intimacy.pester_photos",
                    "intimacy.pester_men_photos",
                ],
            ),
            (
                "CLEAN UP",
                &[
                    "intimacy.strangers.delete_all",
                ],
            ),
        ],
    ),
    (
        "Scenes",
        &[
            (
                "ANIMATION",
                &[
                    "intimacy.pack",
                    "intimacy.auto_size_align",
                    "intimacy.free_scene_movement",
                    "intimacy.enable_trio",
                ],
            ),
            (
                "BODIES",
                &[
                    "intimacy.auto_undress",
                    "intimacy.clothes_guard",
                    "intimacy.erect_pose",
                    "intimacy.breast_physics",
                    "intimacy.butt_physics",
                    crate::climax_fluid_probe::KEY,
                    crate::cadence::KEY,
                ],
            ),
            (
                "ON SCREEN",
                &[
                    "intimacy.scene_camera",
                    "intimacy.scene_panel",
                    "intimacy.scene_panel.controls",
                    "intimacy.scene_prompts",
                    "intimacy.scene_toasts",
                ],
            ),
            (
                "AFTER A SCENE",
                &[
                    "intimacy.scene_refill",
                ],
            ),
        ],
    ),
    (
        "Keybinds",
        &[
            (
                "DEVICE",
                &[
                    "intimacy.device_view",
                ],
            ),
            (
                "KEYBOARD & MOUSE",
                &[
                    "intimacy.key_preset",
                ],
            ),
            (
                "CONTROLLER",
                &[
                    "intimacy.controller_swap",
                ],
            ),
            (
                "WHEN YOU AIM AT SOMEONE",
                &[
                    "intimacy.key_focus_use",
                    "intimacy.key_focus_second",
                    "intimacy.key_focus_send_home",
                    "intimacy.pad_focus_use",
                    "intimacy.pad_focus_second",
                    "intimacy.pad_focus_send_home",
                ],
            ),
            (
                "OUTSIDE A SCENE",
                &[
                    "intimacy.key_quick_start",
                    "intimacy.key_spend_time",
                    "intimacy.key_send_home",
                    "intimacy.key_car_options",
                    "intimacy.key_twerk",
                    "intimacy.pad_quick_start",
                    "intimacy.pad_spend_time",
                    "intimacy.pad_send_home",
                    "intimacy.pad_car_options",
                    "intimacy.pad_twerk",
                    crate::car_hide::KEY,
                ],
            ),
            (
                "DURING A SCENE",
                &[
                    "intimacy.key_end_scene",
                    "intimacy.key_next_stage",
                    "intimacy.key_prev_stage",
                    "intimacy.key_next_pack",
                    "intimacy.key_prev_pack",
                    "intimacy.key_speed_up",
                    "intimacy.key_speed_down",
                    "intimacy.key_cycle_outfit",
                    "intimacy.key_erect_up",
                    "intimacy.key_erect_down",
                    "intimacy.key_fold_panel",
                    "intimacy.key_fluid",
                    "intimacy.pad_end_scene",
                    "intimacy.pad_next_stage",
                    "intimacy.pad_prev_stage",
                    "intimacy.pad_next_pack",
                    "intimacy.pad_prev_pack",
                    "intimacy.pad_speed_up",
                    "intimacy.pad_speed_down",
                    "intimacy.pad_cycle_outfit",
                    "intimacy.pad_fluid",
                ],
            ),
            (
                "CAMERA",
                &[
                    "intimacy.key_cycle_camera",
                    "intimacy.key_cam_pitch_up",
                    "intimacy.key_cam_pitch_down",
                    "intimacy.key_cam_yaw_left",
                    "intimacy.key_cam_yaw_right",
                    "intimacy.key_cam_zoom_in",
                    "intimacy.key_cam_zoom_out",
                    "intimacy.pad_cycle_camera",
                ],
            ),
            (
                "MOVE THE SCENE",
                &[
                    "intimacy.key_move_mod",
                    "intimacy.key_nudge_target",
                    "intimacy.key_nudge_left",
                    "intimacy.key_nudge_right",
                    "intimacy.key_nudge_forward",
                    "intimacy.key_nudge_back",
                    "intimacy.key_nudge_up",
                    "intimacy.key_nudge_down",
                    "intimacy.key_nudge_rot_left",
                    "intimacy.key_nudge_rot_right",
                    "intimacy.key_nudge_reset",
                    "intimacy.pad_move_mod",
                    "intimacy.pad_reset_pos",
                ],
            ),
        ],
    ),
];
