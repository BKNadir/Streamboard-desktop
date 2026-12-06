//! Fenêtre de la barre de sélection.
//!
//! La fenêtre couvre tout l'écran, transparente et « traversable » par la
//! souris : les clics passent au jeu. La barre (et l'assombrissement optionnel
//! de l'écran) sont dessinés dans la page. La fenêtre ne change jamais de
//! taille pendant l'utilisation, ce qui rend l'ouverture fiable.

use crate::config::{BarSettings, Config};
use crate::engine::BarView;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, Monitor, PhysicalPosition, PhysicalSize, WebviewWindow};

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct BarPayload {
    pub view: BarView,
    pub bar: BarSettings,
    /// Mode « placer la barre » : la barre est déplaçable à la souris.
    pub move_mode: bool,
}

pub fn window(app: &AppHandle) -> Option<WebviewWindow> {
    app.get_webview_window("overlay")
}

/// À appeler une fois au démarrage.
pub fn setup(app: &AppHandle) {
    let Some(win) = window(app) else { return };
    let _ = win.set_always_on_top(true);
    let _ = win.set_skip_taskbar(true);
    let _ = win.set_ignore_cursor_events(true);
    #[cfg(windows)]
    win32::make_no_activate(&win);
}

/// Écran où se trouve la souris (sinon l'écran principal).
fn target_monitor(app: &AppHandle) -> Option<Monitor> {
    app.cursor_position()
        .ok()
        .and_then(|p| app.monitor_from_point(p.x, p.y).ok().flatten())
        .or_else(|| app.primary_monitor().ok().flatten())
}

pub fn update(app: &AppHandle, cfg: &Config, view: &BarView, move_mode: bool) {
    let Some(win) = window(app) else { return };
    let payload = BarPayload {
        view: view.clone(),
        bar: cfg.settings.bar.clone(),
        move_mode,
    };
    if !view.open && !move_mode {
        let _ = win.emit("bar-state", payload);
        // toujours traversable une fois cachée, au cas où
        let _ = win.set_ignore_cursor_events(true);
        hide(&win);
        return;
    }
    if let Some(m) = target_monitor(app) {
        let _ = win.set_position(PhysicalPosition::new(m.position().x, m.position().y));
        let _ = win.set_size(PhysicalSize::new(m.size().width, m.size().height));
    }
    // traversable sauf pendant le placement de la barre
    let _ = win.set_ignore_cursor_events(!move_mode);
    let _ = win.emit("bar-state", payload);
    show_no_activate(&win);
}

/// La fenêtre est affichée directement par Windows (sans activation) : Tauri
/// ne le sait pas et ignorerait `hide()`. On la cache donc de la même façon.
fn hide(win: &WebviewWindow) {
    #[cfg(windows)]
    {
        win32::hide(win);
    }
    #[cfg(not(windows))]
    {
        let _ = win.hide();
    }
}

fn show_no_activate(win: &WebviewWindow) {
    #[cfg(windows)]
    {
        win32::show_no_activate(win);
    }
    #[cfg(not(windows))]
    {
        let _ = win.show();
    }
}

#[cfg(windows)]
mod win32 {
    use tauri::WebviewWindow;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::*;

    fn hwnd(win: &WebviewWindow) -> Option<HWND> {
        win.hwnd().ok().map(|h| HWND(h.0 as _))
    }

    /// La barre ne prend jamais le focus et n'apparaît pas dans Alt+Tab.
    pub fn make_no_activate(win: &WebviewWindow) {
        let Some(h) = hwnd(win) else { return };
        unsafe {
            let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
            let add = (WS_EX_NOACTIVATE.0 | WS_EX_TOOLWINDOW.0 | WS_EX_TOPMOST.0) as isize;
            SetWindowLongPtrW(h, GWL_EXSTYLE, ex | add);
        }
    }

    pub fn hide(win: &WebviewWindow) {
        let Some(h) = hwnd(win) else { return };
        unsafe {
            let _ = ShowWindow(h, SW_HIDE);
        }
    }

    pub fn show_no_activate(win: &WebviewWindow) {
        let Some(h) = hwnd(win) else { return };
        unsafe {
            let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
            let _ = SetWindowPos(
                h,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }
}
