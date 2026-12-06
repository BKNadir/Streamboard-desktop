//! Modèle de configuration de StreamBoard, sauvegardé en JSON.
//!
//! Le même format sert pour l'export/import (`.streamboard`).

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const CONFIG_VERSION: u32 = 3;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Config {
    pub version: u32,
    pub settings: Settings,
    /// L'ordre de cette liste est l'ordre des titres dans la barre.
    pub sounds: Vec<Sound>,
    pub triggers: Vec<Trigger>,
    pub tirages: Vec<Tirage>,
    /// Groupes, dans l'ordre : ils décident de ce que la barre affiche.
    pub groups: Vec<Group>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            version: CONFIG_VERSION,
            settings: Settings::default(),
            sounds: Vec::new(),
            triggers: Vec::new(),
            tirages: Vec::new(),
            groups: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub language: String,
    pub launch_at_startup: bool,
    pub start_hidden: bool,
    pub close_to_tray: bool,
    pub check_updates: bool,
    /// Seuil de l'appui long (ms).
    pub long_press_ms: u64,
    /// Fenêtre entre deux clics pour un double/triple clic (ms).
    pub multi_click_ms: u64,
    pub bar: BarSettings,
    pub audio: AudioSettings,
    /// Dossier de cache des sons téléchargés ; `None` = dossier temporaire.
    pub cache_dir: Option<String>,
    /// Raccourcis de barre : un groupe précis peut être choisi par raccourci
    /// (sinon ils utilisent toujours les groupes sélectionnés).
    pub per_shortcut_group: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            language: "fr".into(),
            launch_at_startup: false,
            start_hidden: false,
            close_to_tray: true,
            check_updates: true,
            long_press_ms: 400,
            multi_click_ms: 400,
            bar: BarSettings::default(),
            audio: AudioSettings::default(),
            cache_dir: None,
            per_shortcut_group: false,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum BarPosition {
    #[default]
    Floating,
    Top,
    Bottom,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct BarSettings {
    pub position: BarPosition,
    /// Centre de la barre flottante, en fraction de l'écran (0..1).
    #[serde(deserialize_with = "fraction_or_default")]
    pub float_x: f32,
    #[serde(deserialize_with = "fraction_or_default_y")]
    pub float_y: f32,
    /// Fermeture automatique sans action (ms), 0 = jamais.
    pub auto_close_ms: u64,
    /// Assombrit tout l'écran derrière la barre pour mieux lire.
    pub dim_screen: bool,
    /// Opacité de l'assombrissement (0..1).
    pub dim_opacity: f32,
    /// Taille du texte de la barre (1 = normal).
    pub text_scale: f32,
}

/// Les anciennes configs avaient ici `null` ou des pixels : on revient au défaut.
fn fraction_or<'de, D: serde::Deserializer<'de>>(d: D, default: f32) -> Result<f32, D::Error> {
    let v = Option::<f64>::deserialize(d)?;
    Ok(match v {
        Some(x) if (0.0..=1.0).contains(&x) => x as f32,
        _ => default,
    })
}

fn fraction_or_default<'de, D: serde::Deserializer<'de>>(d: D) -> Result<f32, D::Error> {
    fraction_or(d, 0.5)
}

fn fraction_or_default_y<'de, D: serde::Deserializer<'de>>(d: D) -> Result<f32, D::Error> {
    fraction_or(d, 0.8)
}

impl Default for BarSettings {
    fn default() -> Self {
        Self {
            position: BarPosition::Floating,
            float_x: 0.5,
            float_y: 0.8,
            auto_close_ms: 4000,
            dim_screen: false,
            dim_opacity: 0.45,
            text_scale: 1.0,
        }
    }
}

/// Choix d'un périphérique audio.
#[derive(Debug, Clone, Serialize, PartialEq, Eq, Default)]
#[serde(tag = "use", content = "name", rename_all = "camelCase")]
pub enum DeviceChoice {
    /// Non défini : on suit le périphérique par défaut de Windows.
    #[default]
    Default,
    /// Ne pas utiliser.
    Off,
    /// Un périphérique précis, par son nom.
    Device(String),
}

/// Accepte aussi l'ancien format (`null` = défaut, `"nom"` = périphérique).
impl<'de> Deserialize<'de> for DeviceChoice {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(tag = "use", content = "name", rename_all = "camelCase")]
        enum Tagged {
            Default,
            Off,
            Device(String),
        }
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Any {
            Tagged(Tagged),
            Name(String),
            Null(()),
        }
        Ok(match Any::deserialize(d)? {
            Any::Tagged(Tagged::Default) | Any::Null(()) => DeviceChoice::Default,
            Any::Tagged(Tagged::Off) => DeviceChoice::Off,
            Any::Tagged(Tagged::Device(n)) | Any::Name(n) => DeviceChoice::Device(n),
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct AudioSettings {
    /// Sortie principale (vers Discord / le jeu).
    pub output: DeviceChoice,
    /// Sortie d'écoute (casque).
    pub monitor: DeviceChoice,
    /// Micro à mélanger avec les sons (étape 2).
    pub input: DeviceChoice,
    /// Périphérique de capture pour l'onglet Enregistrement (étape 2).
    pub capture: DeviceChoice,
    pub volume_sounds: f32,
    pub volume_monitor: f32,
    pub volume_mic: f32,
}

impl Default for AudioSettings {
    fn default() -> Self {
        Self {
            output: DeviceChoice::Default,
            monitor: DeviceChoice::Off,
            input: DeviceChoice::Off,
            capture: DeviceChoice::Default,
            volume_sounds: 0.8,
            volume_monitor: 0.5,
            volume_mic: 1.0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Sound {
    pub id: String,
    pub name: String,
    /// Ancien champ « groupe » (≤ 0.1.0) : lu une fois pour la migration, plus écrit.
    #[serde(default, skip_serializing)]
    pub group: String,
    pub source: SoundSource,
    #[serde(default = "one")]
    pub volume: f32,
    #[serde(default)]
    pub mode: PlayMode,
    /// Date d'ajout et de dernière modification (ms depuis 1970), pour trier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<u64>,
}

fn one() -> f32 {
    1.0
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SoundSource {
    File { path: String },
    Url { url: String },
    Recording { path: String },
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum PlayMode {
    /// Arrête la lecture en cours de ce son puis le relance (comme le plugin).
    #[default]
    Restart,
    /// Superpose une nouvelle lecture.
    Overlap,
    /// Si le son joue déjà, l'arrête ; sinon le lance.
    StopIfPlaying,
    /// Joue en boucle jusqu'au prochain déclenchement.
    Loop,
}

/// Un déclencheur : une touche, un bouton ou la molette, avec ses gestes.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Trigger {
    pub id: String,
    pub input: InputSpec,
    /// Le jeu ne reçoit pas la touche si `true`.
    #[serde(default = "yes")]
    pub block: bool,
    #[serde(default)]
    pub gestures: Vec<GestureBinding>,
    /// Pour la molette : nombre de crans dans la fenêtre de temps.
    #[serde(default)]
    pub wheel: Option<WheelSpec>,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum InputSpec {
    /// Touche clavier (code virtuel Windows) + modificateurs.
    Key {
        vk: u32,
        #[serde(default)]
        mods: Mods,
    },
    Mouse {
        button: MouseButton,
        #[serde(default)]
        mods: Mods,
    },
    Wheel {
        up: bool,
        #[serde(default)]
        mods: Mods,
    },
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Mods {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub enum MouseButton {
    Left,
    Right,
    Middle,
    X1,
    X2,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub enum Gesture {
    Single,
    Double,
    Triple,
    Long,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GestureBinding {
    pub gesture: Gesture,
    pub action: Action,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WheelSpec {
    pub notches: u32,
    pub window_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Action {
    /// Joue le son sélectionné dans la barre de ce groupe.
    #[serde(rename_all = "camelCase")]
    PlaySelected {
        group: String,
    },
    /// Ouvre la barre de sélection sur ce groupe ("" = tous les sons).
    #[serde(rename_all = "camelCase")]
    OpenBar {
        group: String,
    },
    #[serde(rename_all = "camelCase")]
    PlaySound {
        sound_id: String,
    },
    #[serde(rename_all = "camelCase")]
    PlayTirage {
        tirage_id: String,
    },
    StopAll,
    /// Barre : titre suivant / précédent (ouvre la barre si elle est fermée).
    /// Pratique pour une molette de clavier (ex. Keychron mappée sur F17/F18).
    #[serde(rename_all = "camelCase")]
    BarStep {
        group: String,
        forward: bool,
    },
    /// Sélectionne le groupe suivant (un seul groupe sélectionné).
    NextGroup,
    /// Sélectionne le groupe précédent.
    PrevGroup,
}

/// Un élément d'un groupe : un son ou un tirage.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(tag = "kind", content = "id", rename_all = "camelCase")]
pub enum ItemRef {
    Sound(String),
    Tirage(String),
}

impl ItemRef {
    /// Clé unique (« s:id » / « t:id »), utilisée par la barre.
    pub fn key(&self) -> String {
        match self {
            ItemRef::Sound(id) => format!("s:{id}"),
            ItemRef::Tirage(id) => format!("t:{id}"),
        }
    }
}

/// Un groupe de sons et de tirages, dans l'ordre choisi.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Group {
    pub id: String,
    pub name: String,
    /// Sélectionné : affiché dans la barre.
    #[serde(default)]
    pub active: bool,
    #[serde(default)]
    pub items: Vec<ItemRef>,
}

/// Un élément prêt à afficher dans la barre.
#[derive(Debug, Clone, PartialEq)]
pub struct HudEntry {
    pub item: ItemRef,
    pub name: String,
}

pub fn new_id() -> String {
    use rand::Rng;
    format!("{:08x}", rand::thread_rng().gen::<u32>())
}

/// Une liste de sons : chaque lecture tire un son au hasard.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Tirage {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub sound_ids: Vec<String>,
    #[serde(default = "yes")]
    pub no_repeat: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<u64>,
}

impl Config {
    pub fn load(path: &Path) -> Config {
        match std::fs::read_to_string(path) {
            Ok(text) => match serde_json::from_str::<Config>(&text) {
                Ok(mut c) => {
                    c.migrate();
                    c
                }
                Err(e) => {
                    log::error!("config illisible ({e}), sauvegarde en .bak et config par défaut");
                    let _ = std::fs::copy(path, path.with_extension("json.bak"));
                    Config::default()
                }
            },
            Err(_) => Config::default(),
        }
    }

    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }

    /// Met à jour une config d'une version précédente.
    pub fn migrate(&mut self) {
        if self.version < 2 {
            // 250 ms était trop court pour un double clic confortable
            if self.settings.multi_click_ms == 250 {
                self.settings.multi_click_ms = 400;
            }
        }
        if self.version < 3 && self.groups.is_empty() {
            // l'ancien texte « groupe » de chaque son devient un vrai groupe, sélectionné
            for s in &self.sounds {
                if s.group.is_empty() {
                    continue;
                }
                match self.groups.iter_mut().find(|g| g.name == s.group) {
                    Some(g) => g.items.push(ItemRef::Sound(s.id.clone())),
                    None => self.groups.push(Group {
                        id: new_id(),
                        name: s.group.clone(),
                        active: true,
                        items: vec![ItemRef::Sound(s.id.clone())],
                    }),
                }
            }
            // les raccourcis visaient un groupe par son nom : on passe à l'identifiant
            let by_name: std::collections::HashMap<String, String> = self
                .groups
                .iter()
                .map(|g| (g.name.clone(), g.id.clone()))
                .collect();
            for t in &mut self.triggers {
                for g in &mut t.gestures {
                    if let Action::PlaySelected { group }
                    | Action::OpenBar { group }
                    | Action::BarStep { group, .. } = &mut g.action
                    {
                        if let Some(id) = by_name.get(group.as_str()) {
                            *group = id.clone();
                        }
                    }
                }
            }
        }
        for s in &mut self.sounds {
            s.group.clear();
        }
        self.version = CONFIG_VERSION;
    }

    fn entry(&self, item: &ItemRef) -> Option<HudEntry> {
        let name = match item {
            ItemRef::Sound(id) => self.sounds.iter().find(|s| &s.id == id)?.name.clone(),
            ItemRef::Tirage(id) => self.tirages.iter().find(|t| &t.id == id)?.name.clone(),
        };
        Some(HudEntry {
            item: item.clone(),
            name,
        })
    }

    /// Contenu de la barre. `group` vide = les groupes sélectionnés, dans l'ordre
    /// des groupes ; un élément présent dans plusieurs groupes n'apparaît qu'une
    /// fois, à sa place dans le premier. Sinon : le groupe donné (par identifiant).
    pub fn hud_entries(&self, group: &str) -> Vec<HudEntry> {
        let mut seen = std::collections::HashSet::new();
        self.groups
            .iter()
            .filter(|g| {
                if group.is_empty() {
                    g.active
                } else {
                    g.id == group
                }
            })
            .flat_map(|g| g.items.iter())
            .filter(|it| seen.insert((*it).clone()))
            .filter_map(|it| self.entry(it))
            .collect()
    }

    /// Nom affiché pour la cible d'une action de barre.
    pub fn hud_label(&self, group: &str) -> String {
        if group.is_empty() {
            self.groups
                .iter()
                .filter(|g| g.active)
                .map(|g| g.name.as_str())
                .collect::<Vec<_>>()
                .join(" + ")
        } else {
            self.groups
                .iter()
                .find(|g| g.id == group)
                .map(|g| g.name.clone())
                .unwrap_or_default()
        }
    }

    pub fn cache_dir(&self) -> PathBuf {
        match &self.settings.cache_dir {
            Some(d) if !d.is_empty() => PathBuf::from(d),
            _ => std::env::temp_dir().join("StreamBoard").join("cache"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_json() {
        let mut c = Config::default();
        c.sounds.push(Sound {
            id: "s1".into(),
            name: "Airhorn".into(),
            group: String::new(),
            source: SoundSource::Url {
                url: "https://exemple.com/a.mp3".into(),
            },
            volume: 0.8,
            mode: PlayMode::Restart,
            created_at: None,
            updated_at: None,
        });
        c.triggers.push(Trigger {
            id: "t1".into(),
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
        c.settings.audio.monitor = DeviceChoice::Device("Casque".into());
        let text = serde_json::to_string(&c).unwrap();
        assert!(text.contains("\"type\":\"openBar\""));
        assert!(text.contains("\"monitor\":{\"use\":\"device\",\"name\":\"Casque\"}"));
        assert!(text.contains("\"output\":{\"use\":\"default\"}"));
        let back: Config = serde_json::from_str(&text).unwrap();
        assert_eq!(c, back);
    }

    fn snd(id: &str, group: &str) -> Sound {
        Sound {
            id: id.into(),
            name: id.into(),
            group: group.into(),
            source: SoundSource::File {
                path: "x.mp3".into(),
            },
            volume: 1.0,
            mode: PlayMode::Restart,
            created_at: None,
            updated_at: None,
        }
    }

    #[test]
    fn old_text_groups_become_real_groups() {
        let mut c = Config {
            version: 2,
            sounds: vec![
                snd("a", "japanes"),
                snd("b", "fun"),
                snd("c", "japanes"),
                snd("d", ""),
            ],
            ..Default::default()
        };
        c.triggers.push(Trigger {
            id: "t".into(),
            input: InputSpec::Key {
                vk: 0x80,
                mods: Mods::default(),
            },
            block: true,
            gestures: vec![GestureBinding {
                gesture: Gesture::Long,
                action: Action::OpenBar {
                    group: "fun".into(),
                },
            }],
            wheel: None,
        });
        c.migrate();
        assert_eq!(c.groups.len(), 2);
        assert_eq!(c.groups[0].name, "japanes");
        assert!(c.groups.iter().all(|g| g.active));
        assert_eq!(
            c.groups[0].items,
            vec![ItemRef::Sound("a".into()), ItemRef::Sound("c".into())]
        );
        let fun = c.groups[1].id.clone();
        assert_eq!(
            c.triggers[0].gestures[0].action,
            Action::OpenBar { group: fun }
        );
        assert!(c.sounds.iter().all(|s| s.group.is_empty()));
        assert!(!serde_json::to_string(&c)
            .unwrap()
            .contains("\"group\":\"japanes\""));
    }

    #[test]
    fn hud_shows_selected_groups_in_order_without_duplicates() {
        let mut c = Config {
            sounds: vec![snd("a", ""), snd("b", ""), snd("c", ""), snd("d", "")],
            ..Default::default()
        };
        c.tirages.push(Tirage {
            id: "r".into(),
            name: "Rires".into(),
            sound_ids: vec![],
            no_repeat: true,
            created_at: None,
            updated_at: None,
        });
        let g = |id: &str, active: bool, items: Vec<ItemRef>| Group {
            id: id.into(),
            name: id.into(),
            active,
            items,
        };
        c.groups = vec![
            g(
                "g1",
                true,
                vec![ItemRef::Sound("b".into()), ItemRef::Tirage("r".into())],
            ),
            g("g2", false, vec![ItemRef::Sound("d".into())]),
            g(
                "g3",
                true,
                vec![
                    ItemRef::Sound("a".into()),
                    ItemRef::Sound("b".into()),
                    ItemRef::Sound("gone".into()),
                ],
            ),
        ];
        let names: Vec<String> = c.hud_entries("").into_iter().map(|e| e.name).collect();
        assert_eq!(names, vec!["b", "Rires", "a"]);
        assert_eq!(c.hud_entries("g2").len(), 1);
        assert_eq!(c.hud_label(""), "g1 + g3");
    }

    #[test]
    fn old_device_format_is_accepted() {
        let c: Config = serde_json::from_str(
            r#"{"settings":{"audio":{"output":null,"monitor":"Casque","input":{"use":"off"}}}}"#,
        )
        .unwrap();
        assert_eq!(c.settings.audio.output, DeviceChoice::Default);
        assert_eq!(
            c.settings.audio.monitor,
            DeviceChoice::Device("Casque".into())
        );
        assert_eq!(c.settings.audio.input, DeviceChoice::Off);
    }

    #[test]
    fn old_bar_position_is_accepted() {
        let c: Config = serde_json::from_str(
            r#"{"settings":{"bar":{"position":"floating","floatX":null,"floatY":812}}}"#,
        )
        .unwrap();
        assert_eq!(c.settings.bar.float_x, 0.5);
        assert_eq!(c.settings.bar.float_y, 0.8);
    }

    #[test]
    fn missing_fields_use_defaults() {
        let c: Config = serde_json::from_str("{\"sounds\":[]}").unwrap();
        assert_eq!(c.settings.long_press_ms, 400);
        assert_eq!(c.settings.bar.position, BarPosition::Floating);
    }
}
