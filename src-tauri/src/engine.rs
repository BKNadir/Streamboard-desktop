//! Le moteur : relie les entrées (hooks), les gestes, la barre de sélection
//! et les actions (jouer un son, un tirage…). Il tourne sur son propre thread.

use crate::config::{Action, Config, Gesture, InputSpec, ItemRef, MouseButton, Sound, Trigger};
use crate::gesture::{GestureEngine, Out, Profile, Timing, WheelBurst};
use crate::input::{self, vk, BlockState, MainInput, RawEvent, RawKind};
use rand::seq::SliceRandom;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub enum Msg {
    /// Événement des hooks globaux.
    Input(RawEvent),
    /// Même événement vu par la fenêtre StreamBoard quand elle a le focus
    /// (secours si les hooks ne le reçoivent pas) : dédoublonné.
    LocalInput(RawEvent),
    Config(Box<Config>),
    StartCapture,
    CancelCapture,
    BarPick(usize),
    BarClose,
    PlaySound(String),
    PlayTirage(String),
    StopAll,
}

/// Ce que le moteur demande à l'application (fenêtres, audio).
pub trait Host {
    fn bar(&self, view: &BarView);
    fn capture(&self, spec: InputSpec);
    fn play(&self, sound: &Sound);
    fn stop_all(&self);
    /// Quitte le placement de la barre sans enregistrer.
    fn end_move_mode(&self);
    /// La sélection de groupes a changé (identifiants des groupes sélectionnés).
    fn groups_changed(&self, active: Vec<String>);
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BarItem {
    /// Clé de l'élément : « s:<id> » (son) ou « t:<id> » (tirage).
    pub id: String,
    /// « sound » ou « tirage ».
    pub kind: String,
    pub name: String,
    pub code: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct BarView {
    pub open: bool,
    /// Cible : "" = groupes sélectionnés, sinon l'identifiant d'un groupe.
    pub group: String,
    /// Nom affiché (noms des groupes).
    pub label: String,
    pub items: Vec<BarItem>,
    pub sel: usize,
    pub searching: bool,
    pub code: String,
    /// Le code tapé correspond-il à un son ?
    pub found: bool,
}

/// Logique de la barre de sélection (sans fenêtre : testable).
#[derive(Debug, Default)]
pub struct Bar {
    pub view: BarView,
    prev_sel: usize,
    pub last_activity: Option<Instant>,
}

pub enum BarResult {
    Changed,
    Close,
    Ignored,
}

impl Bar {
    pub fn open(&mut self, group: &str, items: Vec<BarItem>, sel: usize, now: Instant) {
        let sel = if items.is_empty() {
            0
        } else {
            sel.min(items.len() - 1)
        };
        self.view = BarView {
            open: true,
            group: group.into(),
            items,
            sel,
            ..BarView::default()
        };
        self.last_activity = Some(now);
    }

    pub fn close(&mut self) {
        self.view.open = false;
        self.view.searching = false;
        self.view.code.clear();
        self.last_activity = None;
    }

    fn touch(&mut self, now: Instant) -> BarResult {
        self.last_activity = Some(now);
        BarResult::Changed
    }

    /// Molette vers le bas = titre suivant (la liste défile de droite à gauche).
    pub fn step(&mut self, forward: bool, now: Instant) -> BarResult {
        let n = self.view.items.len();
        if n == 0 {
            return BarResult::Ignored;
        }
        self.view.sel = if forward {
            (self.view.sel + 1) % n
        } else {
            (self.view.sel + n - 1) % n
        };
        self.touch(now)
    }

    pub fn digit(&mut self, d: u8, now: Instant) -> BarResult {
        if !self.view.searching {
            self.prev_sel = self.view.sel;
            self.view.searching = true;
            self.view.code.clear();
        }
        if self.view.code.len() >= 3 {
            return BarResult::Ignored;
        }
        self.view.code.push(char::from(b'0' + d));
        self.apply_code();
        self.touch(now)
    }

    pub fn backspace(&mut self, now: Instant) -> BarResult {
        if !self.view.searching {
            return BarResult::Ignored;
        }
        self.view.code.pop();
        if self.view.code.is_empty() {
            // tout effacé : retour au mode horizontal simple
            self.view.searching = false;
            self.view.found = false;
        } else {
            self.apply_code();
        }
        self.touch(now)
    }

    /// Échap : annule la recherche, ou ferme la barre s'il n'y en a pas.
    pub fn escape(&mut self, now: Instant) -> BarResult {
        if self.view.searching {
            self.view.searching = false;
            self.view.code.clear();
            self.view.found = false;
            self.view.sel = self.prev_sel;
            self.touch(now)
        } else {
            BarResult::Close
        }
    }

    fn apply_code(&mut self) {
        let num: usize = self.view.code.parse().unwrap_or(0);
        self.view.found = num >= 1 && num <= self.view.items.len();
        if self.view.found {
            self.view.sel = num - 1;
        }
    }

    pub fn selected_id(&self) -> Option<&str> {
        self.view.items.get(self.view.sel).map(|i| i.id.as_str())
    }
}

fn profile(t: &Trigger) -> Profile {
    let mut p = Profile {
        max_clicks: 1,
        has_long: false,
    };
    for g in &t.gestures {
        match g.gesture {
            Gesture::Single => {}
            Gesture::Double => p.max_clicks = p.max_clicks.max(2),
            Gesture::Triple => p.max_clicks = p.max_clicks.max(3),
            Gesture::Long => p.has_long = true,
        }
    }
    p
}

pub struct Engine<H: Host> {
    host: H,
    block: Arc<BlockState>,
    cfg: Config,
    gestures: GestureEngine<usize>,
    active: HashMap<MainInput, usize>,
    wheel: HashMap<usize, WheelBurst>,
    bar: Bar,
    /// Son sélectionné par groupe ("" = tous).
    selected: HashMap<String, String>,
    last_tirage: HashMap<String, String>,
    /// Derniers événements reçus (type, instant, venant des hooks ?) pour dédoublonner.
    recent: std::collections::VecDeque<(RawKind, Instant, bool)>,
}

impl<H: Host> Engine<H> {
    pub fn new(host: H, block: Arc<BlockState>, cfg: Config) -> Self {
        let mut e = Engine {
            host,
            block,
            gestures: GestureEngine::new(Timing::default()),
            cfg: Config::default(),
            active: HashMap::new(),
            wheel: HashMap::new(),
            bar: Bar::default(),
            selected: HashMap::new(),
            last_tirage: HashMap::new(),
            recent: std::collections::VecDeque::new(),
        };
        e.set_config(cfg);
        e
    }

    pub fn set_config(&mut self, cfg: Config) {
        self.gestures = GestureEngine::new(Timing {
            long_press: Duration::from_millis(cfg.settings.long_press_ms.max(100)),
            multi_click: Duration::from_millis(cfg.settings.multi_click_ms.max(80)),
        });
        self.active.clear();
        self.wheel.clear();
        if let Ok(mut b) = self.block.blocked.write() {
            b.clear();
            b.extend(cfg.triggers.iter().filter(|t| t.block).map(|t| t.input));
        }
        if self.bar.view.open {
            self.bar.close();
            self.block.bar_open.store(false, Ordering::Relaxed);
            self.host.bar(&self.bar.view);
        }
        self.cfg = cfg;
    }

    pub fn run(mut self, rx: Receiver<Msg>) {
        loop {
            let now = Instant::now();
            let deadline = self.next_deadline();
            let msg = match deadline {
                Some(d) => match rx.recv_timeout(d.saturating_duration_since(now)) {
                    Ok(m) => Some(m),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => return,
                },
                None => match rx.recv() {
                    Ok(m) => Some(m),
                    Err(_) => return,
                },
            };
            match msg {
                Some(m) => self.handle(m, Instant::now()),
                None => self.tick(Instant::now()),
            }
        }
    }

    fn next_deadline(&self) -> Option<Instant> {
        let triggers = &self.cfg.triggers;
        let g = self
            .gestures
            .next_deadline(|i| triggers.get(i).map(profile).unwrap_or_default());
        let auto = self.cfg.settings.bar.auto_close_ms;
        let b = match (self.bar.view.open, self.bar.last_activity) {
            (true, Some(t)) if auto > 0 => Some(t + Duration::from_millis(auto)),
            _ => None,
        };
        match (g, b) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    pub fn tick(&mut self, now: Instant) {
        let triggers = self.cfg.triggers.clone();
        let outs = self
            .gestures
            .tick(now, |i| triggers.get(i).map(profile).unwrap_or_default());
        self.apply(outs);
        let auto = self.cfg.settings.bar.auto_close_ms;
        if let (true, Some(t)) = (self.bar.view.open, self.bar.last_activity) {
            if auto > 0 && now >= t + Duration::from_millis(auto) {
                self.close_bar();
            }
        }
    }

    pub fn handle(&mut self, msg: Msg, now: Instant) {
        match msg {
            Msg::Input(ev) => {
                if self.first_seen(ev, true) {
                    self.input(ev)
                }
            }
            Msg::LocalInput(ev) => {
                if self.first_seen(ev, false) {
                    log::debug!("entrée reçue par la fenêtre (pas par les hooks)");
                    self.input(ev)
                }
            }
            Msg::Config(c) => self.set_config(*c),
            Msg::StartCapture => self.block.capture.store(true, Ordering::Relaxed),
            Msg::CancelCapture => self.block.capture.store(false, Ordering::Relaxed),
            Msg::BarPick(i) => {
                if self.bar.view.open && i < self.bar.view.items.len() {
                    self.bar.view.sel = i;
                    self.remember_selection();
                    self.close_bar();
                }
            }
            Msg::BarClose => self.close_bar(),
            Msg::PlaySound(id) => self.play_id(&id),
            Msg::PlayTirage(id) => self.play_tirage(&id),
            Msg::StopAll => self.host.stop_all(),
        }
        let _ = now;
    }

    /// Vrai si l'événement n'a pas déjà été reçu par l'autre voie (hooks / fenêtre).
    fn first_seen(&mut self, ev: RawEvent, from_hook: bool) -> bool {
        const WINDOW: Duration = Duration::from_millis(150);
        let now = Instant::now();
        while self
            .recent
            .front()
            .is_some_and(|(_, t, _)| now.duration_since(*t) > WINDOW)
        {
            self.recent.pop_front();
        }
        if let Some(pos) = self
            .recent
            .iter()
            .position(|(k, _, h)| *k == ev.kind && *h != from_hook)
        {
            self.recent.remove(pos);
            return false;
        }
        self.recent.push_back((ev.kind, now, from_hook));
        true
    }

    fn input(&mut self, ev: RawEvent) {
        let now = ev.at;
        if self.block.move_mode.load(Ordering::Relaxed)
            && ev.kind == RawKind::Down(MainInput::Key(vk::ESCAPE))
        {
            self.host.end_move_mode();
            return;
        }
        if self.block.capture.load(Ordering::Relaxed) {
            let spec = match ev.kind {
                RawKind::Down(MainInput::Key(k)) if !vk::is_modifier(k) => Some(InputSpec::Key {
                    vk: k,
                    mods: ev.mods,
                }),
                RawKind::Down(MainInput::Mouse(b)) if b != MouseButton::Left => {
                    Some(InputSpec::Mouse {
                        button: b,
                        mods: ev.mods,
                    })
                }
                RawKind::Wheel { up } => Some(InputSpec::Wheel { up, mods: ev.mods }),
                _ => None,
            };
            if let Some(spec) = spec {
                self.block.capture.store(false, Ordering::Relaxed);
                self.host.capture(spec);
            }
            return;
        }

        if self.bar.view.open {
            let r = match ev.kind {
                RawKind::Wheel { up } => Some(self.bar.step(!up, now)),
                RawKind::Down(MainInput::Key(k)) => match (vk::digit(k), k) {
                    (Some(d), _) => Some(self.bar.digit(d, now)),
                    (None, vk::BACK) => Some(self.bar.backspace(now)),
                    (None, vk::ESCAPE) => Some(self.bar.escape(now)),
                    (None, vk::RETURN) => Some(BarResult::Close),
                    (None, vk::RIGHT) => Some(self.bar.step(true, now)),
                    (None, vk::LEFT) => Some(self.bar.step(false, now)),
                    _ => None,
                },
                RawKind::Up(MainInput::Key(k))
                    if vk::digit(k).is_some()
                        || matches!(
                            k,
                            vk::BACK | vk::ESCAPE | vk::RETURN | vk::RIGHT | vk::LEFT
                        ) =>
                {
                    Some(BarResult::Ignored)
                }
                _ => None,
            };
            match r {
                Some(BarResult::Changed) => {
                    self.remember_selection();
                    self.host.bar(&self.bar.view);
                    return;
                }
                Some(BarResult::Close) => {
                    self.remember_selection();
                    self.close_bar();
                    return;
                }
                Some(BarResult::Ignored) => return,
                None => {}
            }
        }

        match ev.kind {
            RawKind::Down(m) => {
                let idx = self.cfg.triggers.iter().position(|t| {
                    input::main_of(&t.input) == Some(m) && input::mods_of(&t.input) == ev.mods
                });
                if idx.is_none() {
                    // diagnostic : bonne touche mais pas les mêmes modificateurs
                    if let Some(t) = self
                        .cfg
                        .triggers
                        .iter()
                        .find(|t| input::main_of(&t.input) == Some(m))
                    {
                        log::debug!(
                            "touche du raccourci « {} » reçue avec d'autres modificateurs ({:?} au lieu de {:?})",
                            t.id,
                            ev.mods,
                            input::mods_of(&t.input)
                        );
                    }
                }
                if let Some(i) = idx {
                    log::debug!("déclencheur « {} » appuyé", self.cfg.triggers[i].id);
                    self.active.insert(m, i);
                    self.gestures.down(i, now);
                }
            }
            RawKind::Up(m) => {
                if let Some(i) = self.active.remove(&m) {
                    let p = self.cfg.triggers.get(i).map(profile).unwrap_or_default();
                    let outs = self.gestures.up(i, p, now);
                    self.apply(outs);
                }
            }
            RawKind::Wheel { up } => {
                let hits: Vec<usize> = self
                    .cfg
                    .triggers
                    .iter()
                    .enumerate()
                    .filter(|(_, t)| t.input == InputSpec::Wheel { up, mods: ev.mods })
                    .map(|(i, _)| i)
                    .collect();
                for i in hits {
                    let spec = self.cfg.triggers[i]
                        .wheel
                        .unwrap_or(crate::config::WheelSpec {
                            notches: 1,
                            window_ms: 500,
                        });
                    let fired = self.wheel.entry(i).or_default().notch(
                        now,
                        spec.notches,
                        Duration::from_millis(spec.window_ms),
                    );
                    if fired {
                        if let Some(a) = self.cfg.triggers[i]
                            .gestures
                            .first()
                            .map(|g| g.action.clone())
                        {
                            self.run_action(a, now);
                        }
                    }
                }
            }
        }
    }

    fn apply(&mut self, outs: Vec<Out<usize>>) {
        for o in outs {
            let (i, g) = match o {
                Out::Clicks(i, 1) => (i, Gesture::Single),
                Out::Clicks(i, 2) => (i, Gesture::Double),
                Out::Clicks(i, _) => (i, Gesture::Triple),
                Out::Long(i) => (i, Gesture::Long),
            };
            let action = self
                .cfg
                .triggers
                .get(i)
                .and_then(|t| t.gestures.iter().find(|b| b.gesture == g))
                .map(|b| b.action.clone());
            log::debug!("geste {g:?} sur le déclencheur n°{i} → {action:?}");
            if let Some(a) = action {
                self.run_action(a, Instant::now());
            }
        }
    }

    fn run_action(&mut self, mut action: Action, now: Instant) {
        // sans « groupe précis par raccourci », la barre suit toujours la sélection
        if !self.cfg.settings.per_shortcut_group {
            if let Action::PlaySelected { group }
            | Action::OpenBar { group }
            | Action::BarStep { group, .. } = &mut action
            {
                group.clear();
            }
        }
        match action {
            Action::OpenBar { group } => {
                if self.bar.view.open {
                    self.close_bar();
                } else {
                    self.open_bar(&group, now);
                }
            }
            Action::BarStep { group, forward } => {
                if self.bar.view.open {
                    if let BarResult::Changed = self.bar.step(forward, now) {
                        self.remember_selection();
                        self.host.bar(&self.bar.view);
                    }
                } else {
                    // premier cran : on ouvre la barre sur le son déjà sélectionné
                    self.open_bar(&group, now);
                }
            }
            Action::PlaySelected { group } => {
                let id = if self.bar.view.open && self.bar.view.group == group {
                    self.bar.selected_id().map(str::to_string)
                } else {
                    None
                }
                .or_else(|| {
                    // le dernier choix, s'il est encore dans la barre ; sinon le premier élément
                    let entries = self.cfg.hud_entries(&group);
                    let last = self.selected.get(&group);
                    entries
                        .iter()
                        .find(|e| Some(&e.item.key()) == last)
                        .or(entries.first())
                        .map(|e| e.item.key())
                });
                if self.bar.view.open {
                    self.remember_selection();
                    self.close_bar();
                }
                if let Some(key) = id {
                    self.play_key(&key);
                }
            }
            Action::NextGroup | Action::PrevGroup => {
                if self.cfg.groups.is_empty() {
                    return;
                }
                let forward = matches!(action, Action::NextGroup);
                let n = self.cfg.groups.len();
                let active: Vec<usize> = (0..n).filter(|&i| self.cfg.groups[i].active).collect();
                let target = match active.as_slice() {
                    [one] if forward => (one + 1) % n,
                    [one] => (one + n - 1) % n,
                    [] => 0,
                    many => many[0],
                };
                for (i, g) in self.cfg.groups.iter_mut().enumerate() {
                    g.active = i == target;
                }
                let ids = vec![self.cfg.groups[target].id.clone()];
                log::debug!("groupe sélectionné : {}", self.cfg.groups[target].name);
                self.host.groups_changed(ids);
                // on montre le nouveau groupe dans la barre
                if self.bar.view.open {
                    self.close_bar();
                }
                self.open_bar("", now);
            }
            Action::PlaySound { sound_id } => self.play_id(&sound_id),
            Action::PlayTirage { tirage_id } => self.play_tirage(&tirage_id),
            Action::StopAll => self.host.stop_all(),
        }
    }

    fn open_bar(&mut self, group: &str, now: Instant) {
        log::debug!("ouverture de la barre (groupe « {group} »)");
        let items: Vec<BarItem> = self
            .cfg
            .hud_entries(group)
            .into_iter()
            .enumerate()
            .map(|(i, e)| BarItem {
                id: e.item.key(),
                kind: match e.item {
                    ItemRef::Sound(_) => "sound".into(),
                    ItemRef::Tirage(_) => "tirage".into(),
                },
                name: e.name,
                code: format!("{:02}", i + 1),
            })
            .collect();
        let sel = self
            .selected
            .get(group)
            .and_then(|id| items.iter().position(|it| &it.id == id))
            .unwrap_or(0);
        self.bar.open(group, items, sel, now);
        self.bar.view.label = self.cfg.hud_label(group);
        self.block.bar_open.store(true, Ordering::Relaxed);
        self.host.bar(&self.bar.view);
    }

    fn remember_selection(&mut self) {
        if let Some(id) = self.bar.selected_id() {
            self.selected
                .insert(self.bar.view.group.clone(), id.to_string());
        }
    }

    fn close_bar(&mut self) {
        if !self.bar.view.open {
            return;
        }
        self.bar.close();
        self.block.bar_open.store(false, Ordering::Relaxed);
        self.host.bar(&self.bar.view);
    }

    /// Joue un élément de la barre (« s:<id> » ou « t:<id> »).
    fn play_key(&mut self, key: &str) {
        match key.split_once(':') {
            Some(("t", id)) => self.play_tirage(id),
            Some(("s", id)) => self.play_id(id),
            _ => self.play_id(key),
        }
    }

    fn play_id(&self, id: &str) {
        if let Some(s) = self.cfg.sounds.iter().find(|s| s.id == id) {
            self.host.play(s);
        }
    }

    fn play_tirage(&mut self, id: &str) {
        let Some(t) = self.cfg.tirages.iter().find(|t| t.id == id) else {
            return;
        };
        let mut pool: Vec<&String> = t
            .sound_ids
            .iter()
            .filter(|sid| self.cfg.sounds.iter().any(|s| &&s.id == sid))
            .collect();
        if t.no_repeat && pool.len() > 1 {
            if let Some(last) = self.last_tirage.get(id) {
                pool.retain(|s| *s != last);
            }
        }
        if let Some(pick) = pool.choose(&mut rand::thread_rng()).map(|s| s.to_string()) {
            self.last_tirage.insert(id.to_string(), pick.clone());
            self.play_id(&pick);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[derive(Default)]
    struct Log {
        played: Vec<String>,
        bars: Vec<BarView>,
    }

    #[derive(Clone, Default)]
    struct TestHost(Rc<RefCell<Log>>);

    impl Host for TestHost {
        fn bar(&self, v: &BarView) {
            self.0.borrow_mut().bars.push(v.clone());
        }
        fn capture(&self, _: InputSpec) {}
        fn play(&self, s: &Sound) {
            self.0.borrow_mut().played.push(s.id.clone());
        }
        fn stop_all(&self) {}
        fn end_move_mode(&self) {}
        fn groups_changed(&self, _: Vec<String>) {}
    }

    fn sound(id: &str) -> Sound {
        Sound {
            id: id.into(),
            name: id.into(),
            group: "Fun".into(),
            source: SoundSource::File {
                path: format!("{id}.mp3"),
            },
            volume: 1.0,
            mode: PlayMode::Restart,
            created_at: None,
            updated_at: None,
        }
    }

    fn setup() -> (Engine<TestHost>, TestHost, Arc<BlockState>) {
        let mut cfg = Config {
            sounds: (1..=12).map(|i| sound(&format!("s{i}"))).collect(),
            ..Default::default()
        };
        cfg.groups.push(Group {
            id: "Fun".into(),
            name: "Fun".into(),
            active: true,
            items: cfg
                .sounds
                .iter()
                .map(|s| ItemRef::Sound(s.id.clone()))
                .collect(),
        });
        cfg.triggers.push(Trigger {
            id: "x2".into(),
            input: InputSpec::Mouse {
                button: MouseButton::X2,
                mods: Mods::default(),
            },
            block: true,
            gestures: vec![
                GestureBinding {
                    gesture: Gesture::Single,
                    action: Action::PlaySelected {
                        group: "Fun".into(),
                    },
                },
                GestureBinding {
                    gesture: Gesture::Long,
                    action: Action::OpenBar {
                        group: "Fun".into(),
                    },
                },
            ],
            wheel: None,
        });
        let host = TestHost::default();
        let block = Arc::new(BlockState::default());
        (Engine::new(host.clone(), block.clone(), cfg), host, block)
    }

    fn ev(kind: RawKind, at: Instant) -> Msg {
        Msg::Input(RawEvent {
            kind,
            mods: Mods::default(),
            at,
        })
    }
    const X2: MainInput = MainInput::Mouse(MouseButton::X2);

    #[test]
    fn click_plays_first_sound_then_long_press_opens_bar_and_selects() {
        let (mut e, host, block) = setup();
        let t = Instant::now();
        e.handle(ev(RawKind::Down(X2), t), t);
        e.handle(ev(RawKind::Up(X2), t + Duration::from_millis(80)), t);
        assert_eq!(host.0.borrow().played, vec!["s1"]);

        // appui long : la barre s'ouvre
        let t2 = t + Duration::from_secs(1);
        e.handle(ev(RawKind::Down(X2), t2), t2);
        e.tick(t2 + Duration::from_millis(400));
        assert!(e.bar.view.open);
        assert!(block.bar_open.load(Ordering::Relaxed));
        e.handle(ev(RawKind::Up(X2), t2 + Duration::from_millis(500)), t2);

        // molette vers le bas x2, puis recherche « 07 », retour arrière x2
        e.handle(ev(RawKind::Wheel { up: false }, t2), t2);
        e.handle(ev(RawKind::Wheel { up: false }, t2), t2);
        assert_eq!(e.bar.view.sel, 2);
        e.handle(ev(RawKind::Down(MainInput::Key(0x60)), t2), t2);
        e.handle(ev(RawKind::Down(MainInput::Key(0x67)), t2), t2);
        assert!(e.bar.view.searching && e.bar.view.found);
        assert_eq!(e.bar.view.sel, 6);
        // Échap : annule la recherche, revient au son d'avant
        e.handle(ev(RawKind::Down(MainInput::Key(vk::ESCAPE)), t2), t2);
        assert!(!e.bar.view.searching);
        assert_eq!(e.bar.view.sel, 2);
        // tout effacer referme la recherche
        e.handle(ev(RawKind::Down(MainInput::Key(0x35)), t2), t2);
        e.handle(ev(RawKind::Down(MainInput::Key(vk::BACK)), t2), t2);
        assert!(!e.bar.view.searching && e.bar.view.open);

        // clic simple : joue le son sélectionné et ferme la barre
        let t3 = t2 + Duration::from_secs(1);
        e.handle(ev(RawKind::Down(X2), t3), t3);
        e.handle(ev(RawKind::Up(X2), t3 + Duration::from_millis(60)), t3);
        assert_eq!(host.0.borrow().played, vec!["s1", "s5"]);
        assert!(!e.bar.view.open);
        assert!(!block.bar_open.load(Ordering::Relaxed));
    }

    #[test]
    fn keyboard_knob_steps_the_bar() {
        let (mut e, host, _b) = setup();
        let mut cfg = e.cfg.clone();
        for (vk, forward) in [(0x80u32, false), (0x81u32, true)] {
            cfg.triggers.push(Trigger {
                id: format!("k{vk}"),
                input: InputSpec::Key {
                    vk,
                    mods: Mods::default(),
                },
                block: true,
                gestures: vec![GestureBinding {
                    gesture: Gesture::Single,
                    action: Action::BarStep {
                        group: "Fun".into(),
                        forward,
                    },
                }],
                wheel: None,
            });
        }
        e.set_config(cfg);
        let t = Instant::now();
        let turn = |e: &mut Engine<TestHost>, vk: u32| {
            e.handle(ev(RawKind::Down(MainInput::Key(vk)), t), t);
            e.handle(ev(RawKind::Up(MainInput::Key(vk)), t), t);
        };
        turn(&mut e, 0x81); // F18 : ouvre la barre
        assert!(e.bar.view.open);
        assert_eq!(e.bar.view.sel, 0);
        turn(&mut e, 0x81);
        turn(&mut e, 0x81);
        assert_eq!(e.bar.view.sel, 2);
        turn(&mut e, 0x80); // F17 : précédent
        assert_eq!(e.bar.view.sel, 1);
        // clic simple sur X2 : joue s2
        e.handle(ev(RawKind::Down(X2), t), t);
        e.handle(ev(RawKind::Up(X2), t), t);
        assert_eq!(host.0.borrow().played, vec!["s2"]);
    }

    #[test]
    fn double_click_with_single_and_long_bound() {
        let (mut e, host, _b) = setup();
        let mut cfg = e.cfg.clone();
        cfg.triggers[0].gestures.push(GestureBinding {
            gesture: Gesture::Double,
            action: Action::PlaySound {
                sound_id: "s9".into(),
            },
        });
        e.set_config(cfg);
        let t = Instant::now();
        let ms = Duration::from_millis;
        e.handle(ev(RawKind::Down(X2), t), t);
        e.handle(ev(RawKind::Up(X2), t + ms(60)), t);
        e.tick(t + ms(200));
        e.handle(ev(RawKind::Down(X2), t + ms(250)), t);
        e.handle(ev(RawKind::Up(X2), t + ms(300)), t);
        assert_eq!(host.0.borrow().played, vec!["s9"]);
        // un clic seul joue après la fenêtre du double clic
        let t2 = t + Duration::from_secs(2);
        e.handle(ev(RawKind::Down(X2), t2), t2);
        e.handle(ev(RawKind::Up(X2), t2 + ms(60)), t2);
        assert_eq!(host.0.borrow().played.len(), 1);
        e.tick(t2 + ms(60) + Duration::from_millis(e.cfg.settings.multi_click_ms));
        assert_eq!(host.0.borrow().played, vec!["s9", "s1"]);
    }

    #[test]
    fn held_key_with_autorepeat_long_press_does_not_also_click() {
        let (mut e, host, _b) = setup();
        let t = Instant::now();
        let ms = Duration::from_millis;
        e.handle(ev(RawKind::Down(X2), t), t);
        e.tick(t + ms(400));
        assert!(e.bar.view.open);
        for k in 1..30u64 {
            e.handle(ev(RawKind::Down(X2), t + ms(400 + k * 50)), t);
            e.tick(t + ms(400 + k * 50));
        }
        e.handle(ev(RawKind::Up(X2), t + ms(2000)), t);
        e.tick(t + ms(3000));
        assert!(
            host.0.borrow().played.is_empty(),
            "joué : {:?}",
            host.0.borrow().played
        );
    }

    #[test]
    fn same_event_from_hook_and_window_counts_once() {
        let (mut e, host, _b) = setup();
        let t = Instant::now();
        let m = |kind| RawEvent {
            kind,
            mods: Mods::default(),
            at: t,
        };
        e.handle(Msg::Input(m(RawKind::Down(X2))), t);
        e.handle(Msg::LocalInput(m(RawKind::Down(X2))), t);
        e.handle(Msg::LocalInput(m(RawKind::Up(X2))), t);
        e.handle(Msg::Input(m(RawKind::Up(X2))), t);
        assert_eq!(host.0.borrow().played, vec!["s1"]);
        // seulement la fenêtre (les hooks n'ont rien reçu) : ça marche aussi
        e.handle(Msg::LocalInput(m(RawKind::Down(X2))), t);
        e.handle(Msg::LocalInput(m(RawKind::Up(X2))), t);
        assert_eq!(host.0.borrow().played, vec!["s1", "s1"]);
    }

    #[test]
    fn tirage_in_bar_plays_a_random_sound_and_next_group_switches() {
        let (mut e, host, _b) = setup();
        let mut cfg = e.cfg.clone();
        cfg.tirages.push(Tirage {
            id: "r".into(),
            name: "Rires".into(),
            sound_ids: vec!["s3".into()],
            no_repeat: true,
            created_at: None,
            updated_at: None,
        });
        cfg.groups.push(Group {
            id: "G2".into(),
            name: "Deux".into(),
            active: false,
            items: vec![ItemRef::Tirage("r".into())],
        });
        e.set_config(cfg);
        let t = Instant::now();
        e.run_action(Action::NextGroup, t);
        assert!(e.bar.view.open);
        assert_eq!(e.bar.view.label, "Deux");
        assert_eq!(e.bar.view.items[0].kind, "tirage");
        e.run_action(
            Action::PlaySelected {
                group: String::new(),
            },
            t,
        );
        assert_eq!(host.0.borrow().played, vec!["s3"]);
        // groupe suivant : on revient au premier
        e.run_action(Action::NextGroup, t);
        assert_eq!(e.bar.view.label, "Fun");
    }

    #[test]
    fn bar_auto_closes() {
        let (mut e, _host, _b) = setup();
        let t = Instant::now();
        e.run_action(
            Action::OpenBar {
                group: "Fun".into(),
            },
            t,
        );
        e.tick(t + Duration::from_millis(3999));
        assert!(e.bar.view.open);
        e.tick(t + Duration::from_millis(4000));
        assert!(!e.bar.view.open);
    }

    #[test]
    fn tirage_never_repeats_twice_in_a_row() {
        let (mut e, host, _b) = setup();
        let mut cfg = e.cfg.clone();
        cfg.tirages.push(Tirage {
            id: "t".into(),
            name: "T".into(),
            sound_ids: vec!["s1".into(), "s2".into()],
            no_repeat: true,
            created_at: None,
            updated_at: None,
        });
        e.set_config(cfg);
        for _ in 0..10 {
            e.play_tirage("t");
        }
        let p = &host.0.borrow().played;
        assert!(p.windows(2).all(|w| w[0] != w[1]));
    }
}
