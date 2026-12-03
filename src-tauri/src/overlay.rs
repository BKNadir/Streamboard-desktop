//! Fenêtre de la barre de sélection : placement (flottante, collée en haut,
//! collée en bas) et affichage sans voler le focus du jeu.

use crate::config::{BarPosition, Config};
use crate::engine::BarView;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewWindow};

/// Hauteurs en pixels logiques ; doivent correspondre à overlay.css.
const BAR_H: f64 = 64.0;
const SEARCH_H: f64 = 58.0;
const FLOAT_W: f64 = 1000.0;

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct BarPayload {
    pub view: BarView,
    pub position: BarPosition,
}

pub fn window(app: &AppHandle) -> Option<WebviewWindow> {
    app.get_webview_window("overlay")
}

/// À appeler une fois au démarrage.
pub fn setup(app: &AppHandle) {
    let Some(win) = window(app) else { return };
    let _ = win.set_always_on_top(true);
    let _ = win.set_skip_taskbar(true);
    #[cfg(windows)]
    win32::make_no_activate(&win);
}

pub fn update(app: &AppHandle, cfg: &Config, view: &BarView) {
    let Some(win) = window(app) else { return };
    let payload = BarPayload { view: view.clone(), position: cfg.settings.bar.position };
    if !view.open {
        let _ = win.hide();
        let _ = win.emit("bar-state", payload);
        return;
    }
    let monitor = win.primary_monitor().ok().flatten().or_else(|| win.current_monitor().ok().flatten());
    let Some(m) = monitor else { return };
    let scale = m.scale_factor();
    let (mx, my) = (m.position().x, m.position().y);
    let (mw, mh) = (m.size().width as i32, m.size().height as i32);
    let bar_h = (BAR_H * scale).round() as i32;
    let search_h = if view.searching { (SEARCH_H * scale).round() as i32 } else { 0 };
    let h = bar_h + search_h;
    let bar = &cfg.settings.bar;
    let (x, y, w) = match bar.position {
        BarPosition::Top => (mx, my, mw),
        BarPosition::Bottom => (mx, my + mh - h, mw),
        BarPosition::Floating => {
            let w = ((FLOAT_W * scale).round() as i32).min(mw);
            let fx = bar.float_x.unwrap_or(mx + (mw - w) / 2);
            let fy = bar.float_y.unwrap_or(my + mh - bar_h - (140.0 * scale) as i32);
            // la recherche s'ouvre au-dessus de la barre : la barre ne bouge pas
            (fx, fy - search_h, w)
        }
    };
    let _ = win.set_size(PhysicalSize::new(w.max(200) as u32, h as u32));
    let _ = win.set_position(PhysicalPosition::new(x, y));
    let _ = win.emit("bar-state", payload);
    show_no_activate(&win);
}

/// Position de la barre flottante (haut de la barre, sans la recherche).
pub fn float_bar_origin(win: &WebviewWindow, searching: bool) -> Option<(i32, i32)> {
    let pos = win.outer_position().ok()?;
    let scale = win.scale_factor().unwrap_or(1.0);
    let off = if searching { (SEARCH_H * scale).round() as i32 } else { 0 };
    Some((pos.x, pos.y + off))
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

    pub fn show_no_activate(win: &WebviewWindow) {
        let Some(h) = hwnd(win) else { return };
        unsafe {
            let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
            let _ = SetWindowPos(h, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
    }
}
