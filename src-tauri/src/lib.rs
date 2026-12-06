mod audio;
mod cache;
mod config;
mod engine;
mod gesture;
mod input;
mod overlay;

use audio::{Audio, AudioCmd};
use config::{Config, Sound, SoundSource};
use engine::{BarView, Engine, Host, Msg};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex, RwLock};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, State, WindowEvent};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};

pub struct AppState {
    cfg: Arc<RwLock<Config>>,
    cfg_path: PathBuf,
    engine: Sender<Msg>,
    audio: Audio,
    bar: Arc<Mutex<BarView>>,
    block: Arc<input::BlockState>,
}

/// Pont entre le moteur et l'application.
struct AppHost {
    app: AppHandle,
    cfg: Arc<RwLock<Config>>,
    audio: Audio,
    bar: Arc<Mutex<BarView>>,
    block: Arc<input::BlockState>,
}

fn sound_path(cfg: &Config, s: &Sound) -> (PathBuf, Option<String>) {
    match &s.source {
        SoundSource::File { path } | SoundSource::Recording { path } => (PathBuf::from(path), None),
        SoundSource::Url { url } => (cache::path_for(&cfg.cache_dir(), url), Some(url.clone())),
    }
}

fn play_sound(audio: &Audio, cfg: &Config, s: &Sound, key: String) {
    let (path, url) = sound_path(cfg, s);
    let (volume, mode) = (s.volume, s.mode);
    match url {
        Some(url) if !path.exists() => {
            // pas (ou plus) en cache : retéléchargement, puis lecture
            let audio = audio.clone();
            let dir = cfg.cache_dir();
            std::thread::spawn(move || match cache::ensure(&dir, &url) {
                Ok(path) => audio.send(AudioCmd::Play {
                    key,
                    path,
                    volume,
                    mode,
                }),
                Err(e) => log::error!("téléchargement de {url} impossible : {e}"),
            });
        }
        _ => audio.send(AudioCmd::Play {
            key,
            path,
            volume,
            mode,
        }),
    }
}

impl Host for AppHost {
    fn bar(&self, view: &BarView) {
        if let Ok(mut b) = self.bar.lock() {
            *b = view.clone();
        }
        let cfg = self.cfg.read().unwrap().clone();
        overlay::update(
            &self.app,
            &cfg,
            view,
            self.block.move_mode.load(Ordering::Relaxed),
        );
    }
    fn capture(&self, spec: config::InputSpec) {
        log::info!("capture -> {spec:?}");
        if let Err(e) = self.app.emit_to("main", "capture-result", spec) {
            log::error!("envoi de la capture à la fenêtre impossible : {e}");
        }
    }
    fn play(&self, s: &Sound) {
        let cfg = self.cfg.read().unwrap();
        play_sound(&self.audio, &cfg, s, s.id.clone());
    }
    fn stop_all(&self) {
        self.audio.send(AudioCmd::StopAll);
    }
    fn end_move_mode(&self) {
        set_move_mode(&self.app, &self.cfg, &self.bar, &self.block, false);
    }
    fn groups_changed(&self, active: Vec<String>) {
        let mut cfg = self.cfg.write().unwrap();
        for g in &mut cfg.groups {
            g.active = active.contains(&g.id);
        }
        if let Some(path) = self.app.try_state::<AppState>().map(|s| s.cfg_path.clone()) {
            if let Err(e) = cfg.save(&path) {
                log::error!("sauvegarde de la sélection de groupes impossible : {e}");
            }
        }
        let _ = self.app.emit_to("main", "config-changed", cfg.clone());
    }
}

type CmdResult<T> = Result<T, String>;
fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

#[tauri::command]
fn get_config(state: State<AppState>) -> Config {
    state.cfg.read().unwrap().clone()
}

fn apply_config(app: &AppHandle, state: &AppState, new: Config) -> CmdResult<()> {
    new.save(&state.cfg_path).map_err(err)?;
    let autostart = new.settings.launch_at_startup;
    state
        .audio
        .send(AudioCmd::Configure(new.settings.audio.clone()));
    let _ = state.engine.send(Msg::Config(Box::new(new.clone())));
    *state.cfg.write().unwrap() = new;
    let al = app.autolaunch();
    let _ = if autostart { al.enable() } else { al.disable() };
    Ok(())
}

#[tauri::command]
fn save_config(app: AppHandle, state: State<AppState>, config: Config) -> CmdResult<()> {
    apply_config(&app, &state, config)
}

#[tauri::command]
fn list_audio_devices() -> audio::Devices {
    audio::list_devices()
}

#[tauri::command]
async fn download_url(state: State<'_, AppState>, url: String) -> CmdResult<String> {
    let dir = state.cfg.read().unwrap().cache_dir();
    tauri::async_runtime::spawn_blocking(move || cache::ensure(&dir, &url))
        .await
        .map_err(err)?
        .map(|p| p.display().to_string())
        .map_err(err)
}

/// Écoute d'un son depuis les réglages (même s'il n'est pas encore sauvegardé).
#[tauri::command]
fn preview_sound(state: State<AppState>, sound: Sound) {
    let cfg = state.cfg.read().unwrap();
    play_sound(&state.audio, &cfg, &sound, format!("preview:{}", sound.id));
}

#[tauri::command]
fn play_sound_id(state: State<AppState>, id: String) {
    let _ = state.engine.send(Msg::PlaySound(id));
}

#[tauri::command]
fn play_tirage(state: State<AppState>, id: String) {
    let _ = state.engine.send(Msg::PlayTirage(id));
}

#[tauri::command]
fn stop_all(state: State<AppState>) {
    let _ = state.engine.send(Msg::StopAll);
}

/// Touche / bouton / molette vu par la fenêtre StreamBoard (secours des hooks).
#[tauri::command]
fn local_input(
    state: State<AppState>,
    kind: String,
    key: Option<u32>,
    button: Option<config::MouseButton>,
    up: Option<bool>,
    mods: config::Mods,
) {
    use input::{MainInput, RawEvent, RawKind};
    let main = match (key, button) {
        (Some(vk), _) => Some(MainInput::Key(vk)),
        (None, Some(b)) => Some(MainInput::Mouse(b)),
        _ => None,
    };
    let kind = match (kind.as_str(), main) {
        ("down", Some(m)) => RawKind::Down(m),
        ("up", Some(m)) => RawKind::Up(m),
        ("wheel", _) => RawKind::Wheel {
            up: up.unwrap_or(false),
        },
        _ => return,
    };
    let _ = state.engine.send(Msg::LocalInput(RawEvent {
        kind,
        mods,
        at: std::time::Instant::now(),
    }));
}

#[tauri::command]
fn start_capture(state: State<AppState>) {
    log::info!("capture demandée");
    let _ = state.engine.send(Msg::StartCapture);
}

#[tauri::command]
fn cancel_capture(state: State<AppState>) {
    let _ = state.engine.send(Msg::CancelCapture);
}

#[tauri::command]
fn export_config(state: State<AppState>, path: String) -> CmdResult<()> {
    let cfg = state.cfg.read().unwrap().clone();
    std::fs::write(path, serde_json::to_vec_pretty(&cfg).map_err(err)?).map_err(err)
}

#[tauri::command]
fn import_config(app: AppHandle, state: State<AppState>, path: String) -> CmdResult<Config> {
    let text = std::fs::read_to_string(path).map_err(err)?;
    let mut cfg: Config =
        serde_json::from_str(&text).map_err(|e| format!("fichier invalide : {e}"))?;
    cfg.migrate();
    apply_config(&app, &state, cfg.clone())?;
    Ok(cfg)
}

#[tauri::command]
fn cache_info(state: State<AppState>) -> cache::CacheInfo {
    cache::info(&state.cfg.read().unwrap().cache_dir())
}

#[tauri::command]
fn clear_cache(state: State<AppState>) -> CmdResult<()> {
    cache::clear(&state.cfg.read().unwrap().cache_dir()).map_err(err)
}

#[tauri::command]
fn get_bar_state(state: State<AppState>) -> overlay::BarPayload {
    overlay::BarPayload {
        view: state.bar.lock().unwrap().clone(),
        bar: state.cfg.read().unwrap().settings.bar.clone(),
        move_mode: state.block.move_mode.load(Ordering::Relaxed),
    }
}

#[tauri::command]
fn bar_pick(state: State<AppState>, index: usize) {
    let _ = state.engine.send(Msg::BarPick(index));
}

#[tauri::command]
fn bar_close(state: State<AppState>) {
    let _ = state.engine.send(Msg::BarClose);
}

fn set_move_mode(
    app: &AppHandle,
    cfg: &RwLock<Config>,
    bar: &Mutex<BarView>,
    block: &input::BlockState,
    on: bool,
) {
    block.move_mode.store(on, Ordering::Relaxed);
    let cfg = cfg.read().unwrap().clone();
    let view = if on {
        BarView {
            open: true,
            group: String::new(),
            label: cfg.hud_label(""),
            items: {
                let mut entries: Vec<(String, String, String)> = cfg
                    .hud_entries("")
                    .into_iter()
                    .map(|e| {
                        let kind = if matches!(e.item, config::ItemRef::Tirage(_)) {
                            "tirage"
                        } else {
                            "sound"
                        };
                        (e.item.key(), kind.to_string(), e.name)
                    })
                    .collect();
                if entries.is_empty() {
                    entries = cfg
                        .sounds
                        .iter()
                        .map(|s| (format!("s:{}", s.id), "sound".to_string(), s.name.clone()))
                        .collect();
                }
                entries
                    .into_iter()
                    .enumerate()
                    .map(|(i, (id, kind, name))| engine::BarItem {
                        id,
                        kind,
                        name,
                        code: format!("{:02}", i + 1),
                    })
                    .collect()
            },
            ..BarView::default()
        }
    } else {
        bar.lock().unwrap().clone()
    };
    overlay::update(app, &cfg, &view, on);
    let _ = app.emit_to("main", "move-mode", on);
}

/// Mode « placer la barre » : affiche la barre, déplaçable à la souris.
/// Échap, « Annuler » ou un clic hors de la barre en sortent sans enregistrer.
#[tauri::command]
fn bar_move_mode(app: AppHandle, state: State<AppState>, on: bool) {
    set_move_mode(&app, &state.cfg, &state.bar, &state.block, on);
}

/// Nouvelle position de la barre flottante (centre, en fraction de l'écran).
#[tauri::command]
fn bar_set_position(app: AppHandle, state: State<AppState>, x: f32, y: f32) -> CmdResult<()> {
    let mut cfg = state.cfg.write().unwrap();
    cfg.settings.bar.float_x = x.clamp(0.0, 1.0);
    cfg.settings.bar.float_y = y.clamp(0.0, 1.0);
    cfg.save(&state.cfg_path).map_err(err)?;
    let _ = app.emit_to("main", "config-changed", cfg.clone());
    Ok(())
}

#[tauri::command]
fn stop_sound(state: State<AppState>, key: String) {
    state.audio.send(AudioCmd::Stop { key });
}

fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

fn tray_labels(lang: &str) -> (&'static str, &'static str, &'static str) {
    match lang {
        "en" => ("Open StreamBoard", "Stop all sounds", "Quit"),
        "es" => ("Abrir StreamBoard", "Detener todos los sonidos", "Salir"),
        "it" => ("Apri StreamBoard", "Ferma tutti i suoni", "Esci"),
        "de" => ("StreamBoard öffnen", "Alle Sounds stoppen", "Beenden"),
        "nl" => ("StreamBoard openen", "Alle geluiden stoppen", "Afsluiten"),
        _ => ("Ouvrir StreamBoard", "Arrêter tous les sons", "Quitter"),
    }
}

/// Journal : console, ou fichier si STREAMBOARD_LOG_DIR est défini (build local de test).
fn init_logging() {
    let mut b = env_logger::Builder::from_env(
        env_logger::Env::default().default_filter_or("info,streamboard_lib=debug"),
    );
    if let Ok(dir) = std::env::var("STREAMBOARD_LOG_DIR") {
        let _ = std::fs::create_dir_all(&dir);
        if let Ok(f) = std::fs::File::create(PathBuf::from(dir).join("streamboard.log")) {
            b.target(env_logger::Target::Pipe(Box::new(f)));
        }
    }
    let _ = b.try_init();
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    init_logging();

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main(app)
        }))
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            Some(vec!["--hidden"]),
        ))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let handle = app.handle().clone();
            let cfg_path = app.path().app_config_dir()?.join("config.json");
            let cfg = Config::load(&cfg_path);
            let shared = Arc::new(RwLock::new(cfg.clone()));
            let h2 = handle.clone();
            let audio = Audio::start(
                cfg.settings.audio.clone(),
                Box::new(move |keys: Vec<String>| {
                    let _ = h2.emit_to("main", "playing", keys);
                }),
            );
            let block = Arc::new(input::BlockState::default());
            let bar = Arc::new(Mutex::new(BarView::default()));

            // L'état doit exister avant que les fenêtres appellent les commandes.
            let (tx, rx) = channel::<Msg>();
            app.manage(AppState {
                cfg: shared.clone(),
                cfg_path,
                engine: tx.clone(),
                audio: audio.clone(),
                bar: bar.clone(),
                block: block.clone(),
            });

            // moteur + hooks
            let host = AppHost {
                app: handle.clone(),
                cfg: shared.clone(),
                audio: audio.clone(),
                bar: bar.clone(),
                block: block.clone(),
            };
            let (block2, cfg2) = (block.clone(), cfg.clone());
            std::thread::Builder::new()
                .name("streamboard-engine".into())
                .spawn(move || Engine::new(host, block2, cfg2).run(rx))?;
            let (raw_tx, raw_rx) = channel();
            let fwd = tx.clone();
            std::thread::spawn(move || {
                while let Ok(ev) = raw_rx.recv() {
                    if fwd.send(Msg::Input(ev)).is_err() {
                        break;
                    }
                }
            });
            input::start(raw_tx, block);
            overlay::setup(&handle);

            // zone de notification
            let (l_open, l_stop, l_quit) = tray_labels(&cfg.settings.language);
            let open = MenuItem::with_id(app, "open", l_open, true, None::<&str>)?;
            let stop = MenuItem::with_id(app, "stop", l_stop, true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", l_quit, true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&open, &stop, &quit])?;
            let mut tray = TrayIconBuilder::with_id("main")
                .tooltip("StreamBoard")
                .menu(&menu);
            if let Some(icon) = app.default_window_icon() {
                tray = tray.icon(icon.clone());
            }
            tray.show_menu_on_left_click(false)
                .on_menu_event(|app, ev| match ev.id.as_ref() {
                    "open" => show_main(app),
                    "stop" => {
                        let _ = app.state::<AppState>().engine.send(Msg::StopAll);
                    }
                    "quit" => app.exit(0),
                    _ => {}
                })
                .on_tray_icon_event(|tray, ev| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = ev
                    {
                        show_main(tray.app_handle());
                    }
                })
                .build(app)?;

            let hidden = cfg.settings.start_hidden || std::env::args().any(|a| a == "--hidden");
            if !hidden {
                show_main(&handle);
            }
            Ok(())
        })
        .on_window_event(|win, ev| {
            if let WindowEvent::Focused(f) = ev {
                log::debug!(
                    "fenêtre « {} » {}",
                    win.label(),
                    if *f {
                        "au premier plan"
                    } else {
                        "en arrière-plan"
                    }
                );
            }
            if let WindowEvent::CloseRequested { api, .. } = ev {
                if win.label() == "main" {
                    let to_tray = win
                        .app_handle()
                        .state::<AppState>()
                        .cfg
                        .read()
                        .unwrap()
                        .settings
                        .close_to_tray;
                    if to_tray {
                        api.prevent_close();
                        let _ = win.hide();
                    } else {
                        win.app_handle().exit(0);
                    }
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_config,
            save_config,
            list_audio_devices,
            download_url,
            preview_sound,
            play_sound_id,
            play_tirage,
            stop_all,
            start_capture,
            cancel_capture,
            export_config,
            import_config,
            cache_info,
            clear_cache,
            get_bar_state,
            bar_pick,
            bar_close,
            bar_move_mode,
            bar_set_position,
            stop_sound,
            local_input
        ])
        .run(tauri::generate_context!())
        .expect("erreur au lancement de StreamBoard");
}
