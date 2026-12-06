//! Lecture audio sur un thread dédié (les flux rodio ne sont pas `Send`).
//!
//! Chaque son joue sur la sortie principale et, si elle est choisie, sur la
//! sortie d'écoute (casque).

use crate::config::{AudioSettings, DeviceChoice, PlayMode};
use rodio::cpal::traits::{DeviceTrait, HostTrait};
use rodio::{Decoder, OutputStream, OutputStreamHandle, Sink, Source};
use serde::Serialize;
use std::collections::HashMap;
use std::fs::File;
use std::io::BufReader;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Sender};

pub enum AudioCmd {
    Configure(AudioSettings),
    Play {
        key: String,
        path: PathBuf,
        volume: f32,
        mode: PlayMode,
    },
    StopAll,
    Stop {
        key: String,
    },
}

/// Appelée quand la liste des sons en cours change (clés des sons).
pub type OnPlaying = Box<dyn Fn(Vec<String>) + Send>;

#[derive(Clone)]
pub struct Audio {
    tx: Sender<AudioCmd>,
}

impl Audio {
    pub fn start(settings: AudioSettings, on_playing: OnPlaying) -> Audio {
        let (tx, rx) = channel::<AudioCmd>();
        std::thread::Builder::new()
            .name("streamboard-audio".into())
            .spawn(move || {
                let mut p = Player::new(settings);
                let mut reported: Vec<String> = Vec::new();
                loop {
                    match rx.recv_timeout(std::time::Duration::from_millis(150)) {
                        Ok(cmd) => p.handle(cmd),
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => p.cleanup(),
                        Err(_) => return,
                    }
                    let mut now: Vec<String> = p.playing.keys().cloned().collect();
                    now.sort();
                    if now != reported {
                        on_playing(now.clone());
                        reported = now;
                    }
                }
            })
            .expect("thread audio");
        Audio { tx }
    }

    pub fn send(&self, cmd: AudioCmd) {
        let _ = self.tx.send(cmd);
    }
}

struct Out {
    _stream: OutputStream,
    handle: OutputStreamHandle,
    /// Nom réel du périphérique (pour ne pas jouer deux fois sur le même).
    name: String,
}

fn default_output_name() -> Option<String> {
    rodio::cpal::default_host()
        .default_output_device()
        .and_then(|d| d.name().ok())
}

/// Ouvre la sortie choisie. `fallback` : si le périphérique nommé a disparu,
/// utiliser la sortie par défaut plutôt que rien.
fn open(choice: &DeviceChoice, fallback: bool) -> Option<Out> {
    let host = rodio::cpal::default_host();
    let device = match choice {
        DeviceChoice::Off => return None,
        DeviceChoice::Default => host.default_output_device(),
        DeviceChoice::Device(n) => {
            let found = host
                .output_devices()
                .ok()
                .and_then(|mut it| it.find(|d| d.name().map(|x| &x == n).unwrap_or(false)));
            match (found, fallback) {
                (Some(d), _) => Some(d),
                (None, true) => {
                    log::warn!("sortie audio « {n} » introuvable, sortie par défaut utilisée");
                    host.default_output_device()
                }
                (None, false) => {
                    log::warn!("sortie audio « {n} » introuvable, ignorée");
                    None
                }
            }
        }
    }?;
    let name = device.name().unwrap_or_default();
    match OutputStream::try_from_device(&device) {
        Ok((s, h)) => Some(Out {
            _stream: s,
            handle: h,
            name,
        }),
        Err(e) => {
            log::error!("ouverture de la sortie audio « {name} » impossible : {e}");
            None
        }
    }
}

struct Player {
    settings: AudioSettings,
    main: Option<Out>,
    monitor: Option<Out>,
    playing: HashMap<String, Vec<Sink>>,
}

impl Player {
    fn new(settings: AudioSettings) -> Self {
        let mut p = Player {
            settings: AudioSettings::default(),
            main: None,
            monitor: None,
            playing: HashMap::new(),
        };
        p.configure(settings);
        p
    }

    fn configure(&mut self, s: AudioSettings) {
        let first = self.main.is_none() && self.monitor.is_none();
        if first || s.output != self.settings.output {
            self.main = open(&s.output, true);
        }
        if first || s.monitor != self.settings.monitor {
            self.monitor = open(&s.monitor, false);
        }
        self.settings = s;
    }

    fn cleanup(&mut self) {
        self.playing.retain(|_, v| {
            v.retain(|s| !s.empty());
            !v.is_empty()
        });
    }

    fn handle(&mut self, cmd: AudioCmd) {
        self.cleanup();
        match cmd {
            AudioCmd::Stop { key } => self.stop(&key),
            AudioCmd::Configure(s) => self.configure(s),
            AudioCmd::StopAll => {
                for (_, v) in self.playing.drain() {
                    v.into_iter().for_each(|s| s.stop());
                }
            }
            AudioCmd::Play {
                key,
                path,
                volume,
                mode,
            } => {
                let is_playing = self.playing.contains_key(&key);
                match mode {
                    PlayMode::Restart => self.stop(&key),
                    PlayMode::StopIfPlaying | PlayMode::Loop if is_playing => {
                        self.stop(&key);
                        return;
                    }
                    _ => {}
                }
                let looped = mode == PlayMode::Loop;
                let mut sinks = Vec::new();
                let vol_main = volume * self.settings.volume_sounds;
                let vol_mon = volume * self.settings.volume_monitor;
                // écoute sur le même périphérique que la sortie principale : une seule lecture
                let same =
                    matches!((&self.main, &self.monitor), (Some(a), Some(b)) if a.name == b.name);
                let monitor = if same { None } else { self.monitor.as_ref() };
                if self.main.is_none() && monitor.is_none() {
                    log::warn!("aucune sortie audio active");
                }
                for (out, vol) in [(self.main.as_ref(), vol_main), (monitor, vol_mon)] {
                    let Some(out) = out else { continue };
                    match play_on(&out.handle, &path, vol, looped) {
                        Ok(s) => sinks.push(s),
                        Err(e) => {
                            log::error!("lecture de {} impossible : {e}", path.display());
                            return;
                        }
                    }
                }
                self.playing.entry(key).or_default().extend(sinks);
            }
        }
    }

    fn stop(&mut self, key: &str) {
        if let Some(v) = self.playing.remove(key) {
            v.into_iter().for_each(|s| s.stop());
        }
    }
}

fn play_on(
    handle: &OutputStreamHandle,
    path: &PathBuf,
    volume: f32,
    looped: bool,
) -> anyhow::Result<Sink> {
    let sink = Sink::try_new(handle)?;
    sink.set_volume(volume);
    let file = BufReader::new(File::open(path)?);
    if looped {
        sink.append(Decoder::new(file)?.repeat_infinite());
    } else {
        sink.append(Decoder::new(file)?);
    }
    Ok(sink)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Devices {
    pub outputs: Vec<String>,
    pub inputs: Vec<String>,
    /// Périphériques par défaut de Windows (affichés pour « Non défini »).
    pub default_output: Option<String>,
    pub default_input: Option<String>,
}

pub fn list_devices() -> Devices {
    let host = rodio::cpal::default_host();
    let names = |it: Option<Vec<rodio::cpal::Device>>| -> Vec<String> {
        it.unwrap_or_default()
            .iter()
            .filter_map(|d| d.name().ok())
            .collect()
    };
    Devices {
        outputs: names(host.output_devices().ok().map(|i| i.collect())),
        inputs: names(host.input_devices().ok().map(|i| i.collect())),
        default_output: default_output_name(),
        default_input: host.default_input_device().and_then(|d| d.name().ok()),
    }
}
