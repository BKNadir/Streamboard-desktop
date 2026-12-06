//! Hooks bas niveau Windows. Le callback doit rester très rapide : il lit
//! l'état partagé, décide de bloquer ou non, et poste l'événement au moteur.

use super::{BlockState, MainInput, RawEvent, RawKind};
use crate::config::{Mods, MouseButton};
use std::collections::HashSet;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::*;

struct Ctx {
    tx: Sender<RawEvent>,
    block: Arc<BlockState>,
    /// Appuis bloqués : leur relâchement doit l'être aussi.
    swallowed: Mutex<HashSet<MainInput>>,
}

static CTX: OnceLock<Ctx> = OnceLock::new();

pub fn start(tx: Sender<RawEvent>, block: Arc<BlockState>) {
    if CTX
        .set(Ctx {
            tx,
            block,
            swallowed: Mutex::new(HashSet::new()),
        })
        .is_err()
    {
        return;
    }
    std::thread::Builder::new()
        .name("streamboard-hooks".into())
        .spawn(|| unsafe {
            let hmod = GetModuleHandleW(PCWSTR::null()).unwrap_or_default();
            let hinst = HINSTANCE(hmod.0);
            let kb = SetWindowsHookExW(WH_KEYBOARD_LL, Some(kb_proc), hinst, 0);
            let ms = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), hinst, 0);
            match (&kb, &ms) {
                (Ok(_), Ok(_)) => log::info!("hooks clavier et souris installés"),
                _ => log::error!(
                    "impossible d'installer les hooks : clavier {:?}, souris {:?}",
                    kb.as_ref().err(),
                    ms.as_ref().err()
                ),
            }
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        })
        .expect("thread des hooks");
}

fn pressed(vk: u16) -> bool {
    unsafe { GetAsyncKeyState(vk as i32) < 0 }
}

fn current_mods() -> Mods {
    Mods {
        ctrl: pressed(VK_CONTROL.0),
        alt: pressed(VK_MENU.0),
        shift: pressed(VK_SHIFT.0),
        win: pressed(VK_LWIN.0) || pressed(VK_RWIN.0),
    }
}

/// Retourne `true` si l'événement doit être bloqué.
fn handle(kind: RawKind) -> bool {
    let Some(ctx) = CTX.get() else { return false };
    let mods = current_mods();
    let block = match kind {
        RawKind::Down(m) => {
            let b = ctx.block.should_block(kind, mods);
            if b {
                if let Ok(mut s) = ctx.swallowed.lock() {
                    s.insert(m);
                }
            }
            b
        }
        RawKind::Up(m) => ctx
            .swallowed
            .lock()
            .map(|mut s| s.remove(&m))
            .unwrap_or(false),
        RawKind::Wheel { .. } => ctx.block.should_block(kind, mods),
    };
    let _ = ctx.tx.send(RawEvent {
        kind,
        mods,
        at: Instant::now(),
    });
    block
}

unsafe extern "system" fn kb_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let info = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
        let injected = info.flags.0 & LLKHF_INJECTED.0 != 0;
        let msg = wparam.0 as u32;
        let key = MainInput::Key(info.vkCode);
        let kind = match msg {
            WM_KEYDOWN | WM_SYSKEYDOWN => Some(RawKind::Down(key)),
            WM_KEYUP | WM_SYSKEYUP => Some(RawKind::Up(key)),
            _ => None,
        };
        if let (Some(kind), false) = (kind, injected) {
            if handle(kind) {
                return LRESULT(1);
            }
        }
    }
    CallNextHookEx(HHOOK::default(), code, wparam, lparam)
}

unsafe extern "system" fn mouse_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let info = &*(lparam.0 as *const MSLLHOOKSTRUCT);
        let injected = info.flags & LLMHF_INJECTED != 0;
        let hi = (info.mouseData >> 16) as u16;
        let xbtn = if hi == 1 {
            MouseButton::X1
        } else {
            MouseButton::X2
        };
        let kind = match wparam.0 as u32 {
            WM_LBUTTONDOWN => Some(RawKind::Down(MainInput::Mouse(MouseButton::Left))),
            WM_LBUTTONUP => Some(RawKind::Up(MainInput::Mouse(MouseButton::Left))),
            WM_RBUTTONDOWN => Some(RawKind::Down(MainInput::Mouse(MouseButton::Right))),
            WM_RBUTTONUP => Some(RawKind::Up(MainInput::Mouse(MouseButton::Right))),
            WM_MBUTTONDOWN => Some(RawKind::Down(MainInput::Mouse(MouseButton::Middle))),
            WM_MBUTTONUP => Some(RawKind::Up(MainInput::Mouse(MouseButton::Middle))),
            WM_XBUTTONDOWN => Some(RawKind::Down(MainInput::Mouse(xbtn))),
            WM_XBUTTONUP => Some(RawKind::Up(MainInput::Mouse(xbtn))),
            WM_MOUSEWHEEL => Some(RawKind::Wheel {
                up: (hi as i16) > 0,
            }),
            _ => None,
        };
        if let (Some(kind), false) = (kind, injected) {
            if handle(kind) {
                return LRESULT(1);
            }
        }
    }
    CallNextHookEx(HHOOK::default(), code, wparam, lparam)
}
