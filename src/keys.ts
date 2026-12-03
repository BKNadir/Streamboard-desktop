// Noms lisibles des entrées (codes virtuels Windows).
import type { InputSpec, Mods } from "./types";
import { t } from "./i18n";

const NAMED: Record<number, string> = {
  0x08: "Backspace", 0x09: "Tab", 0x0d: "Enter", 0x13: "Pause", 0x14: "CapsLock", 0x1b: "Esc",
  0x20: "Space", 0x21: "PageUp", 0x22: "PageDown", 0x23: "End", 0x24: "Home",
  0x25: "←", 0x26: "↑", 0x27: "→", 0x28: "↓", 0x2c: "PrintScreen", 0x2d: "Insert", 0x2e: "Delete",
  0x6a: "Num *", 0x6b: "Num +", 0x6d: "Num -", 0x6e: "Num .", 0x6f: "Num /",
  0x90: "NumLock", 0x91: "ScrollLock", 0xad: "Mute", 0xae: "Vol-", 0xaf: "Vol+",
  0xb0: "Next", 0xb1: "Prev", 0xb2: "Stop", 0xb3: "Play/Pause",
  0xba: ";", 0xbb: "=", 0xbc: ",", 0xbd: "-", 0xbe: ".", 0xbf: "/", 0xc0: "`",
  0xdb: "[", 0xdc: "\\", 0xdd: "]", 0xde: "'",
};

export function vkName(vk: number): string {
  if (NAMED[vk]) return NAMED[vk];
  if (vk >= 0x30 && vk <= 0x39) return String.fromCharCode(vk);
  if (vk >= 0x41 && vk <= 0x5a) return String.fromCharCode(vk);
  if (vk >= 0x60 && vk <= 0x69) return `Num ${vk - 0x60}`;
  if (vk >= 0x70 && vk <= 0x87) return `F${vk - 0x6f}`;
  return `0x${vk.toString(16).toUpperCase()}`;
}

function modsPrefix(m: Mods): string {
  const p: string[] = [];
  if (m.ctrl) p.push("Ctrl");
  if (m.alt) p.push("Alt");
  if (m.shift) p.push("Shift");
  if (m.win) p.push("Win");
  return p.length ? p.join(" + ") + " + " : "";
}

export function inputLabel(spec: InputSpec): string {
  const pre = modsPrefix(spec.mods);
  switch (spec.kind) {
    case "key":
      return pre + vkName(spec.vk);
    case "mouse":
      return pre + t(`mouse.${spec.button}`);
    case "wheel":
      return pre + t(spec.up ? "mouse.wheelUp" : "mouse.wheelDown");
  }
}

export function sameInput(a: InputSpec, b: InputSpec): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}
