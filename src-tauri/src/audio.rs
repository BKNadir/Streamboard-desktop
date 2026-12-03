//! Lecture audio sur un thread dédié (les flux rodio ne sont pas `Send`).
//!
//! Chaque son joue sur la sortie principale et, si elle est choisie, sur la
//! sortie d'écoute (casque).

use crate::config::{AudioSettings, PlayMode};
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
    Play { key: String, path: PathBuf, volume: f32, mode: PlayMode },
    StopAll,
}

#[derive(Clone)]
pub struct Audio {
    tx: Sender<AudioCmd>,
}

impl Audio {
    pub fn start(settings: AudioSettings) -> Audio {
        let (tx, rx) = channel::<AudioCmd>();
        std::thread::Builder::new()
            .name("streamboard-audio".into())
            .spawn(move || {
                let mut p = Player::new(settings);
                while let Ok(cmd) = rx.recv() {
                    p.handle(cmd);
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
}

fn open(name: Option<&str>) -> Option<Out> {
    let res = match name {
        None => OutputStream::try_default(),
        Some(n) => {
            let host = rodio::cpal::default_host();
            let dev = host
                .output_devices()
                .ok()
                .and_then(|mut it| it.find(|d| d.name().map(|x| x == n).unwrap_or(false)));
            match dev {
                Some(d) => OutputStream::try_from_device(&d),
                None => {
                    log::warn!("sortie audio « {n} » introuvable, sortie par défaut utilisée");
                    OutputStream::try_default()
                }
            }
        }
    };
    match res {
        Ok((s, h)) => Some(Out { _stream: s, handle: h }),
        Err(e) => {
            log::error!("ouverture de la sortie audio impossible : {e}");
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
        let mut p = Player { settings: AudioSettings::default(), main: None, monitor: None, playing: HashMap::new() };
        p.configure(settings);
        p
    }

    fn configure(&mut self, s: AudioSettings) {
        if self.main.is_none() || s.output != self.settings.output {
            self.main = open(s.output.as_deref());
        }
        if s.monitor != self.settings.monitor || (s.monitor.is_some() && self.monitor.is_none()) {
            self.monitor = s.monitor.as_deref().and_then(|n| open(Some(n)));
        }
        self.settings = s;
    }

    fn handle(&mut self, cmd: AudioCmd) {
        self.playing.retain(|_, v| {
            v.retain(|s| !s.empty());
            !v.is_empty()
        });
        match cmd {
            AudioCmd::Configure(s) => self.configure(s),
            AudioCmd::StopAll => {
                for (_, v) in self.playing.drain() {
                    v.into_iter().for_each(|s| s.stop());
                }
            }
            AudioCmd::Play { key, path, volume, mode } => {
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
                for (out, vol) in [(self.main.as_ref(), vol_main), (self.monitor.as_ref(), vol_mon)] {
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

fn play_on(handle: &OutputStreamHandle, path: &PathBuf, volume: f32, looped: bool) -> anyhow::Result<Sink> {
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
}

pub fn list_devices() -> Devices {
    let host = rodio::cpal::default_host();
    let names = |it: Option<Vec<rodio::cpal::Device>>| -> Vec<String> {
        it.unwrap_or_default().iter().filter_map(|d| d.name().ok()).collect()
    };
    Devices {
        outputs: names(host.output_devices().ok().map(|i| i.collect())),
        inputs: names(host.input_devices().ok().map(|i| i.collect())),
    }
}
