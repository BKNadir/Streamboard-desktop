// Miroir des types Rust (src-tauri/src/config.rs).

export type BarPosition = "floating" | "top" | "bottom";
export type PlayMode = "restart" | "overlap" | "stopIfPlaying" | "loop";
export type MouseButton = "left" | "right" | "middle" | "x1" | "x2";
export type Gesture = "single" | "double" | "triple" | "long";

/** « Non défini » (défaut de Windows), « Ne pas utiliser », ou un périphérique précis. */
export type DeviceChoice = { use: "default" } | { use: "off" } | { use: "device"; name: string };

export interface Mods {
  ctrl: boolean;
  alt: boolean;
  shift: boolean;
  win: boolean;
}

export type InputSpec =
  | { kind: "key"; vk: number; mods: Mods }
  | { kind: "mouse"; button: MouseButton; mods: Mods }
  | { kind: "wheel"; up: boolean; mods: Mods };

export type Action =
  | { type: "playSelected"; group: string }
  | { type: "openBar"; group: string }
  | { type: "playSound"; soundId: string }
  | { type: "playTirage"; tirageId: string }
  | { type: "stopAll" }
  | { type: "barStep"; group: string; forward: boolean };

export interface GestureBinding {
  gesture: Gesture;
  action: Action;
}

export interface Trigger {
  id: string;
  input: InputSpec;
  block: boolean;
  gestures: GestureBinding[];
  wheel?: { notches: number; windowMs: number } | null;
}

export type SoundSource =
  | { kind: "file"; path: string }
  | { kind: "url"; url: string }
  | { kind: "recording"; path: string };

export interface Sound {
  id: string;
  name: string;
  group: string;
  source: SoundSource;
  volume: number;
  mode: PlayMode;
}

export interface Tirage {
  id: string;
  name: string;
  soundIds: string[];
  noRepeat: boolean;
}

export interface BarSettings {
  position: BarPosition;
  /** Centre de la barre flottante, en fraction de l'écran. */
  floatX: number;
  floatY: number;
  autoCloseMs: number;
  dimScreen: boolean;
  dimOpacity: number;
  textScale: number;
}

export interface Settings {
  language: string;
  launchAtStartup: boolean;
  startHidden: boolean;
  closeToTray: boolean;
  checkUpdates: boolean;
  longPressMs: number;
  multiClickMs: number;
  bar: BarSettings;
  audio: {
    output: DeviceChoice;
    monitor: DeviceChoice;
    input: DeviceChoice;
    capture: DeviceChoice;
    volumeSounds: number;
    volumeMonitor: number;
    volumeMic: number;
  };
  cacheDir?: string | null;
}

export interface Config {
  version: number;
  settings: Settings;
  sounds: Sound[];
  triggers: Trigger[];
  tirages: Tirage[];
}

export interface BarItem {
  id: string;
  name: string;
  code: string;
}

export interface BarView {
  open: boolean;
  group: string;
  items: BarItem[];
  sel: number;
  searching: boolean;
  code: string;
  found: boolean;
}

export interface BarPayload {
  view: BarView;
  bar: BarSettings;
  moveMode: boolean;
}

export const newId = (): string =>
  (crypto as Crypto & { randomUUID(): string }).randomUUID().slice(0, 8);
