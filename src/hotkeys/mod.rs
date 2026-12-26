//! Hotkey Handling Module
//!
//! Centralizes keyboard shortcut handling for the application.
//! Split into global hotkeys and view-specific hotkeys.

mod global;
mod layout;
mod remote;
mod tab_numbers;

pub(crate) use global::{
    action_to_message, key_combo, key_press_to_keycode, repeats_while_held, resolve_action,
};
#[cfg(test)]
pub(crate) use layout::LATIN_LAYOUT_LOCK;
pub(crate) use layout::{layout_independent_key, typed_char};
pub(crate) use remote::{acts_once_per_press, is_remote_back, remote_key_alias, unnamed_key_code};
pub(crate) use tab_numbers::{
    by_tab_order, key_that_opens, number_that_opens, numbered_tab, opened_by,
};
