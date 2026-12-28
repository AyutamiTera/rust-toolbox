pub mod bridge;
mod bugfix;
pub mod chat;
pub mod client_data;
pub use toolbox_plugin::{commands, js_number, library};
pub mod console;
pub mod const_data;
pub mod desktop;
pub mod disk_space;
pub mod engine;
pub mod external;
mod extra_ports;
pub mod frontend;
pub mod game;
pub mod game_model;
pub mod import;
pub mod instance;
pub use toolbox_input as input;
pub mod interface;
pub mod library_state;
pub mod mod_store;
pub mod mod_windows;
pub mod packages;
#[cfg(feature = "memory-profile")]
pub mod memory_profile;
pub use toolbox_plugin::host::packet;
pub mod ping;
pub use toolbox_plugin::desk as screens;
pub mod plugins;
pub mod ports;
pub mod profile;
pub mod query;
pub mod random;
pub mod runtime;
pub mod session;
pub mod settings;
pub use toolbox_compact::{compact_attributes, snapshot_value};
mod connection;
#[cfg(feature = "shinra-preview")]
pub mod shinra;
#[cfg(feature = "shinra-preview")]
pub mod shinra_files;
pub mod tcp_stats;
pub use toolbox_core::test_env;
#[cfg(test)]
extern crate self as toolbox_native;
#[cfg(test)]
#[path = "../tests/support/built_in.rs"]
mod built_in;
pub mod transfer;
pub mod transport;
pub mod updates;
mod web;

/// Hints every Windows heap in this process to coalesce and release unused committed
/// segments after large transient work (game-data archiving, logout, engine stop, GPK staging).
/// Never call on packet hot paths.
pub fn compact_heap() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Memory::{GetProcessHeaps, HeapCompact, GetProcessHeap};
        let mut stack = [std::ptr::null_mut(); 32];
        let count = GetProcessHeaps(stack.len() as u32, stack.as_mut_ptr()) as usize;
        if count == 0 {
            let heap = GetProcessHeap();
            if !heap.is_null() {
                HeapCompact(heap, 0);
            }
            return;
        }
        if count <= stack.len() {
            for &heap in &stack[..count] {
                if !heap.is_null() {
                    HeapCompact(heap, 0);
                }
            }
        } else {
            let mut heaps = vec![std::ptr::null_mut(); count];
            let filled = GetProcessHeaps(heaps.len() as u32, heaps.as_mut_ptr()) as usize;
            for &heap in &heaps[..filled.min(heaps.len())] {
                if !heap.is_null() {
                    HeapCompact(heap, 0);
                }
            }
        }
    }
}

/// Compacts all process heaps and asks Windows Memory Manager to trim unused resident
/// working-set pages back to the OS after cold lifecycle transitions (engine stop, game
/// disconnect, large data/GPK ingestion completion, window close, minimize to tray).
/// Never call on packet hot paths, render loops, or periodic polling timers.
pub fn reclaim_memory() {
    compact_heap();
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::{
            Memory::SetProcessWorkingSetSizeEx,
            Threading::GetCurrentProcess,
        };
        // Passing (usize::MAX, usize::MAX) instructs Windows to trim unused working-set
        // pages without imposing artificial hard min/max quotas.
        let _ = SetProcessWorkingSetSizeEx(GetCurrentProcess(), usize::MAX, usize::MAX, 0);
    }
}
/// What the app needs from downloaded mods: their settings, and what their pages and windows show.
/// The mods themselves are not part of it.
mod mods {
    pub use toolbox_mod_aacoin as aacoin;
    pub use toolbox_mod_achievement_tracker as achievements;
    pub use toolbox_mod_auto_boss_cards as auto_boss_cards;
    pub use toolbox_mod_auto_ice_lances as auto_ice_lances;
    pub use toolbox_mod_auto_pot as auto_pot;
    pub use toolbox_mod_battle_notify as battle;
    pub use toolbox_mod_broker_checker as broker_checker;
    pub use toolbox_mod_broker_watcher as broker_watcher;
    pub use toolbox_mod_camera_control as camera_control;
    pub use toolbox_mod_dynamic_day as dynamic_day;
    pub use toolbox_mod_emulator_swapper as emulator_swapper;
    pub use toolbox_mod_fps_utils as fps;
    pub use toolbox_mod_lotus_cycle as lotus_cycle;
    pub use toolbox_mod_macro_maker as macro_maker;
    pub use toolbox_mod_ngsp_100 as ngsp;
    pub use toolbox_mod_ninja_skill_effects as ninja_skill_effects;
    pub use toolbox_mod_packet_logger as logger;
    pub use toolbox_mod_party_deaths_notifier as party_deaths;
    pub use toolbox_mod_ping_remover_legacy as ping_remover;
    pub use toolbox_mod_preset_switch as preset_switch;
    pub use toolbox_mod_priest_colors as priest_colors;
    pub use toolbox_mod_resistance_tracker as resistance_tracker;
    pub use toolbox_mod_skill_direction_warrior as skill_direction;
    pub use toolbox_mod_no_more_auras as no_more_auras;
    pub use toolbox_mod_sorc_arcane_pulse_charge as sorc_arcane_pulse_charge;
    pub use toolbox_mod_sorc_fusion_counter as sorc_fusion_counter;
    pub use toolbox_mod_tcc as tcc;
    pub use toolbox_mod_tera_guide as guide;
    pub use toolbox_mod_translate_chat as translate;
    pub use toolbox_mod_translate_chat_ai as translate_ai;
    pub use toolbox_mod_true_everful_nostrum as everful_nostrum;
    pub use toolbox_mod_warrior_edge_ui as edge_ui;
    pub use toolbox_mod_warrior_scythe_counter as scythe_counter;
}
pub use mods::*;
