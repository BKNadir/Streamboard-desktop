//! Entrées clavier/souris globales.
//!
//! Sous Windows : hooks bas niveau (`WH_KEYBOARD_LL`, `WH_MOUSE_LL`), qui
//! permettent aussi de « bloquer » une touche pour que le jeu ne la reçoive
//! pas. Ailleurs : pas encore implémenté (macOS demandera l'autorisation
//! « Accessibilité »).

#![cfg_attr(not(windows), allow(dead_code))]

use crate::config::{InputSpec, Mods, MouseButton};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, RwLock};
use std::time::Instant;

#[cfg(windows)]
mod windows;

/// Entrée « principale », sans les modificateurs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MainInput {
    Key(u32),
    Mouse(MouseButton),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RawKind {
    Down(MainInput),
    Up(MainInput),
    Wheel { up: bool },
}

#[derive(Debug, Clone, Copy)]
pub struct RawEvent {
    pub kind: RawKind,
    pub mods: Mods,
    pub at: Instant,
}

pub fn main_of(spec: &InputSpec) -> Option<MainInput> {
    match *spec {
        InputSpec::Key { vk, .. } => Some(MainInput::Key(vk)),
        InputSpec::Mouse { button, .. } => Some(MainInput::Mouse(button)),
        InputSpec::Wheel { .. } => None,
    }
}

pub fn mods_of(spec: &InputSpec) -> Mods {
    match *spec {
        InputSpec::Key { mods, .. }
        | InputSpec::Mouse { mods, .. }
        | InputSpec::Wheel { mods, .. } => mods,
    }
}

/// Codes virtuels utiles (identiques aux VK Windows).
pub mod vk {
    pub const BACK: u32 = 0x08;
    pub const RETURN: u32 = 0x0D;
    pub const ESCAPE: u32 = 0x1B;
    pub const LEFT: u32 = 0x25;
    pub const RIGHT: u32 = 0x27;

    pub fn is_modifier(vk: u32) -> bool {
        matches!(vk, 0x10..=0x12 | 0xA0..=0xA5 | 0x5B | 0x5C)
    }

    /// Chiffre 0-9 (rangée du haut ou pavé numérique).
    pub fn digit(vk: u32) -> Option<u8> {
        match vk {
            0x30..=0x39 => Some((vk - 0x30) as u8),
            0x60..=0x69 => Some((vk - 0x60) as u8),
            _ => None,
        }
    }
}

/// État partagé, lu par le hook pour décider en quelques microsecondes si
/// l'événement doit être bloqué.
#[derive(Default)]
pub struct BlockState {
    /// La barre est ouverte : molette, chiffres, Échap, Entrée… sont pour elle.
    pub bar_open: AtomicBool,
    /// Capture d'un nouveau raccourci en cours.
    pub capture: AtomicBool,
    /// Placement de la barre en cours : Échap annule.
    pub move_mode: AtomicBool,
    /// Entrées (avec modificateurs) à ne pas transmettre au jeu.
    pub blocked: RwLock<HashSet<InputSpec>>,
}

impl BlockState {
    /// Faut-il bloquer cet événement ? (Le relâchement suit l'appui : géré
    /// par le hook.)
    pub fn should_block(&self, kind: RawKind, mods: Mods) -> bool {
        let bar = self.bar_open.load(Ordering::Relaxed);
        let capture = self.capture.load(Ordering::Relaxed);
        match kind {
            RawKind::Down(MainInput::Key(k)) | RawKind::Up(MainInput::Key(k)) => {
                if vk::is_modifier(k) {
                    return false;
                }
                if capture || (k == vk::ESCAPE && self.move_mode.load(Ordering::Relaxed)) {
                    return true;
                }
                if bar
                    && (vk::digit(k).is_some()
                        || matches!(k, vk::ESCAPE | vk::RETURN | vk::BACK | vk::LEFT | vk::RIGHT))
                {
                    return true;
                }
                self.is_blocked(InputSpec::Key { vk: k, mods })
            }
            RawKind::Down(MainInput::Mouse(b)) | RawKind::Up(MainInput::Mouse(b)) => {
                if capture && b != MouseButton::Left {
                    return true;
                }
                self.is_blocked(InputSpec::Mouse { button: b, mods })
            }
            RawKind::Wheel { up } => {
                bar || capture || self.is_blocked(InputSpec::Wheel { up, mods })
            }
        }
    }

    fn is_blocked(&self, spec: InputSpec) -> bool {
        self.blocked
            .read()
            .map(|s| s.contains(&spec))
            .unwrap_or(false)
    }
}

/// Démarre l'écoute globale. Les événements partent dans `tx`.
pub fn start(tx: Sender<RawEvent>, block: Arc<BlockState>) {
    #[cfg(windows)]
    windows::start(tx, block);
    #[cfg(not(windows))]
    {
        let _ = (tx, block);
        log::warn!("écoute globale du clavier/souris pas encore disponible sur cette plateforme");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bar_open_blocks_digits_and_wheel_only() {
        let b = BlockState::default();
        let m = Mods::default();
        assert!(!b.should_block(RawKind::Wheel { up: true }, m));
        b.bar_open.store(true, Ordering::Relaxed);
        assert!(b.should_block(RawKind::Wheel { up: true }, m));
        assert!(b.should_block(RawKind::Down(MainInput::Key(0x63)), m)); // pavé 3
        assert!(b.should_block(RawKind::Down(MainInput::Key(vk::ESCAPE)), m));
        assert!(!b.should_block(RawKind::Down(MainInput::Key(0x41)), m)); // A
        assert!(!b.should_block(RawKind::Down(MainInput::Key(0x11)), m)); // Ctrl
    }

    #[test]
    fn blocked_trigger_respects_mods() {
        let b = BlockState::default();
        let ctrl = Mods {
            ctrl: true,
            ..Mods::default()
        };
        b.blocked.write().unwrap().insert(InputSpec::Key {
            vk: 0x74,
            mods: ctrl,
        });
        assert!(b.should_block(RawKind::Down(MainInput::Key(0x74)), ctrl));
        assert!(!b.should_block(RawKind::Down(MainInput::Key(0x74)), Mods::default()));
    }
}
