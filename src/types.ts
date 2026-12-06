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
  | { type: "barStep"; group: string; forward: boolean }
  | { type: "nextGroup" }
  | { type: "prevGroup" };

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
  source: SoundSource;
  volume: number;
  mode: PlayMode;
  /** Ajout / dernière modification (ms depuis 1970). */
  createdAt?: number;
  updatedAt?: number;
}

export interface Tirage {
  id: string;
  name: string;
  soundIds: string[];
  noRepeat: boolean;
  createdAt?: number;
  updatedAt?: number;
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
  /** Un groupe précis peut être choisi par raccourci (sinon : groupes sélectionnés). */
  perShortcutGroup: boolean;
}

/** Élément d'un groupe : un son ou un tirage. */
export interface ItemRef {
  kind: "sound" | "tirage";
  id: string;
}

export interface Group {
  id: string;
  name: string;
  /** Sélectionné : affiché dans la barre. */
  active: boolean;
  items: ItemRef[];
}

export interface Config {
  version: number;
  settings: Settings;
  sounds: Sound[];
  triggers: Trigger[];
  tirages: Tirage[];
  groups: Group[];
}

export interface BarItem {
  id: string;
  kind: "sound" | "tirage";
  name: string;
  code: string;
}

export interface BarView {
  open: boolean;
  group: string;
  label: string;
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
