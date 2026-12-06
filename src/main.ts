import { invoke } from "@tauri-apps/api/core";

/** Appelle une commande en réessayant tant que le backend démarre. */
async function ready<T>(cmd: string): Promise<T> {
  for (let i = 0; ; i++) {
    try {
      return await invoke<T>(cmd);
    } catch (e) {
      if (i >= 50) throw e;
      await new Promise((r) => setTimeout(r, 100));
    }
  }
}
import { listen } from "@tauri-apps/api/event";
import { open, save } from "@tauri-apps/plugin-dialog";
import { openPath } from "@tauri-apps/plugin-opener";
import "./styles.css";
import logoUrl from "./assets/logo.svg";
import { h, option } from "./dom";
import { LANGUAGES, setLanguage, t } from "./i18n";
import { inputLabel, sameInput } from "./keys";
import { getVersion } from "@tauri-apps/api/app";
import { openUrl } from "@tauri-apps/plugin-opener";
import type { Group, ItemRef } from "./types";
import type { Action, Config, DeviceChoice, Gesture, InputSpec, PlayMode, Sound, Tirage, Trigger } from "./types";
import { newId } from "./types";

type Tab = "sounds" | "tirages" | "groups" | "shortcuts" | "recording" | "about" | "settings";
type Capture =
  | { mode: "new" }
  | { mode: "replace"; triggerId: string }
  | { mode: "sound"; soundId: string }
  | { mode: "tirage"; tirageId: string };

interface CacheInfo {
  dir: string;
  count: number;
  bytes: number;
}

let cfg!: Config;
let tab: Tab = "sounds";
let selGroup: string | null = null;
let appVersion = "";
let selTrigger: string | null = null;
let selTirage: string | null = null;
let capture: Capture | null = null;
let devices: { outputs: string[]; inputs: string[]; defaultOutput?: string | null; defaultInput?: string | null } = { outputs: [], inputs: [] };
let cacheInfo: CacheInfo | null = null;
let notice: { text: string; error: boolean } | null = null;
let saveTimer: number | undefined;
/** Clés des sons en cours de lecture (id, ou "preview:id" pour l'écoute). */
let playing = new Set<string>();
let moveMode = false;

const app = document.getElementById("app")!;

// ---------- sauvegarde ----------

function persist(rerender = true): void {
  window.clearTimeout(saveTimer);
  saveTimer = window.setTimeout(() => {
    invoke("save_config", { config: cfg }).catch((e) => flash(String(e), true));
  }, 250);
  if (rerender) render();
}

function flash(text: string, error = false): void {
  notice = { text, error };
  render();
  window.setTimeout(() => {
    notice = null;
    render();
  }, 4000);
}

function formatBytes(n: number): string {
  if (n < 1024 * 1024) return t("unit.kb", { n: (n / 1024).toFixed(1) });
  return t("unit.mb", { n: (n / 1024 / 1024).toFixed(1) });
}

// ---------- aides ----------

const GESTURES: Gesture[] = ["single", "double", "triple", "long"];

function groups(): Group[] {
  return cfg.groups ?? [];
}

/** "" = les groupes sélectionnés ; sinon l'identifiant d'un groupe. */
function groupLabel(id: string): string {
  return id ? groups().find((g) => g.id === id)?.name ?? "?" : t("groups.selected");
}

function sameItem(a: ItemRef, b: ItemRef): boolean {
  return a.kind === b.kind && a.id === b.id;
}

function groupsOf(item: ItemRef): Group[] {
  return groups().filter((g) => g.items.some((x) => sameItem(x, item)));
}

function removeFromGroups(item: ItemRef): void {
  groups().forEach((g) => (g.items = g.items.filter((x) => !sameItem(x, item))));
}

/** Étiquettes des groupes d'un son ou d'un tirage, avec ajout et retrait. */
function groupChips(item: ItemRef): HTMLElement {
  const mine = groupsOf(item);
  const others = groups().filter((g) => !mine.includes(g));
  return h(
    "div",
    { class: "chips" },
    mine.map((g) =>
      h(
        "span",
        { class: "chip group" },
        g.name,
        h(
          "button",
          {
            class: "chip-x",
            type: "button",
            "aria-label": t("groups.removeFrom", { name: g.name }),
            onclick: () => ((g.items = g.items.filter((x) => !sameItem(x, item))), touchItem(item), persist()),
          },
          "×",
        ),
      ),
    ),
    others.length
      ? h(
          "select",
          {
            class: "chip-add",
            "aria-label": t("groups.addTo"),
            onchange: (e: Event) => {
              const g = groups().find((x) => x.id === (e.target as HTMLSelectElement).value);
              if (g) {
                g.items.push({ ...item });
                touchItem(item);
                persist();
              }
            },
          },
          option("", "+", true),
          others.map((g) => option(g.id, g.name, false)),
        )
      : groups().length === 0
        ? h("button", { class: "chip add", type: "button", onclick: () => ((tab = "groups"), render()) }, t("groups.create"))
        : null,
  );
}

function actionLabel(a: Action): string {
  switch (a.type) {
    case "playSelected":
      return t("action.playSelected.short", { group: groupLabel(a.group) });
    case "openBar":
      return t("action.openBar.short", { group: groupLabel(a.group) });
    case "playSound":
      return t("action.playSound.short", { name: cfg.sounds.find((s) => s.id === a.soundId)?.name ?? "?" });
    case "playTirage":
      return t("action.playTirage.short", { name: cfg.tirages.find((x) => x.id === a.tirageId)?.name ?? "?" });
    case "stopAll":
      return t("action.stopAll");
    case "barStep":
      return t(a.forward ? "action.barNext.short" : "action.barPrev.short", { group: groupLabel(a.group) });
    case "nextGroup":
      return t("action.nextGroup");
    case "prevGroup":
      return t("action.prevGroup");
  }
}

function triggerSummary(tr: Trigger): string {
  if (!tr.gestures.length) return t("shortcuts.noAction");
  return tr.gestures.map((g) => `${t(`gesture.${g.gesture}`)} → ${actionLabel(g.action)}`).join(" · ");
}

type UiAction = Exclude<Action["type"], "barStep"> | "barNext" | "barPrev";

function uiType(a: Action | null): UiAction | "none" {
  if (!a) return "none";
  if (a.type === "barStep") return a.forward ? "barNext" : "barPrev";
  return a.type;
}

function defaultAction(type: UiAction): Action {
  const g = "";
  switch (type) {
    case "nextGroup":
    case "prevGroup":
      return { type };
    case "barNext":
      return { type: "barStep", group: g, forward: true };
    case "barPrev":
      return { type: "barStep", group: g, forward: false };
    case "playSelected":
      return { type, group: g };
    case "openBar":
      return { type, group: g };
    case "playSound":
      return { type, soundId: cfg.sounds[0]?.id ?? "" };
    case "playTirage":
      return { type, tirageId: cfg.tirages[0]?.id ?? "" };
    case "stopAll":
      return { type };
  }
}

// ---------- listes : recherche, tri, pagination ----------

type SortKey = "manual" | "name" | "created" | "updated";
interface ListState {
  q: string;
  sort: SortKey;
  page: number;
  size: number;
}
const lists: Record<string, ListState> = {};

function listState(key: string): ListState {
  return (lists[key] ??= { q: "", sort: "manual", page: 0, size: 25 });
}

/** Le tri « manuel » sans recherche permet de réordonner au glisser-déposer. */
function isManual(key: string): boolean {
  const st = listState(key);
  return st.sort === "manual" && st.q.trim() === "";
}

function norm(x: string): string {
  return x.normalize("NFD").replace(/[\u0300-\u036f]/g, "").toLowerCase();
}

function applyList<T>(key: string, items: T[], text: (x: T) => string, dates?: (x: T) => { c?: number; u?: number }): { rows: T[]; total: number } {
  const st = listState(key);
  const q = norm(st.q.trim());
  let out = q ? items.filter((x) => norm(text(x)).includes(q)) : [...items];
  if (st.sort === "name") out.sort((a, b) => text(a).localeCompare(text(b), undefined, { sensitivity: "base" }));
  else if (st.sort === "created" && dates) out.sort((a, b) => (dates(b).c ?? 0) - (dates(a).c ?? 0));
  else if (st.sort === "updated" && dates) out.sort((a, b) => (dates(b).u ?? dates(b).c ?? 0) - (dates(a).u ?? dates(a).c ?? 0));
  const total = out.length;
  const pages = Math.max(1, Math.ceil(total / st.size));
  if (st.page >= pages) st.page = pages - 1;
  return { rows: out.slice(st.page * st.size, (st.page + 1) * st.size), total };
}

function listToolbar(key: string, withDates: boolean): HTMLElement {
  const st = listState(key);
  const sorts: SortKey[] = withDates ? ["manual", "name", "created", "updated"] : ["manual", "name"];
  return h(
    "div",
    { class: "list-tools" },
    h("input", {
      type: "search",
      value: st.q,
      placeholder: t("list.search"),
      "aria-label": t("list.search"),
      "data-key": `q-${key}`,
      oninput: (e: Event) => ((st.q = (e.target as HTMLInputElement).value), (st.page = 0), render()),
    }),
    h(
      "select",
      { "aria-label": t("list.sortBy"), onchange: (e: Event) => ((st.sort = (e.target as HTMLSelectElement).value as SortKey), (st.page = 0), render()) },
      sorts.map((x) => option(x, t(`list.sort.${x}`), st.sort === x)),
    ),
  );
}

function pager(key: string, total: number): HTMLElement | null {
  const st = listState(key);
  const pages = Math.max(1, Math.ceil(total / st.size));
  if (total <= 10) return null;
  return h(
    "div",
    { class: "pager" },
    h("button", { class: "btn ghost", type: "button", disabled: st.page === 0, onclick: () => (st.page--, render()) }, "‹ ", t("list.prev")),
    h("span", { class: "muted small" }, t("list.page", { p: st.page + 1, n: pages, total })),
    h("button", { class: "btn ghost", type: "button", disabled: st.page >= pages - 1, onclick: () => (st.page++, render()) }, t("list.next"), " ›"),
    h(
      "select",
      { "aria-label": t("list.perPageLabel"), onchange: (e: Event) => ((st.size = Number((e.target as HTMLSelectElement).value)), (st.page = 0), render()) },
      [10, 25, 50, 100].map((n) => option(String(n), t("list.perPage", { n }), st.size === n)),
    ),
  );
}

function fmtDate(ms?: number): string {
  return ms ? new Date(ms).toLocaleDateString(document.documentElement.lang || undefined) : "";
}

function touch(o: { updatedAt?: number }): void {
  o.updatedAt = Date.now();
}

function touchItem(item: ItemRef): void {
  const o = item.kind === "sound" ? cfg.sounds.find((x) => x.id === item.id) : cfg.tirages.find((x) => x.id === item.id);
  if (o) touch(o);
}

// ---------- capture d'un raccourci ----------

async function startCapture(c: Capture): Promise<void> {
  capture = c;
  render();
  await invoke("start_capture");
}

async function cancelCapture(): Promise<void> {
  capture = null;
  render();
  await invoke("cancel_capture");
}

// Quand la fenêtre StreamBoard est au premier plan, la touche arrive aussi (ou
// seulement) dans la page : on la capture ici, avec les mêmes codes que Windows.
function modsOf(e: KeyboardEvent | MouseEvent | WheelEvent) {
  return { ctrl: e.ctrlKey, alt: e.altKey, shift: e.shiftKey, win: e.metaKey };
}

function localCapture(spec: InputSpec | null, e: Event): void {
  if (!capture || !spec) return;
  e.preventDefault();
  e.stopPropagation();
  invoke("cancel_capture");
  onCaptured(spec);
}

window.addEventListener(
  "keydown",
  (e) => {
    if (!capture) return;
    const vk = e.keyCode;
    if ([16, 17, 18, 91, 92].includes(vk) || vk === 0) return; // modificateur seul
    localCapture({ kind: "key", vk, mods: modsOf(e) }, e);
  },
  true,
);

window.addEventListener(
  "mousedown",
  (e) => {
    if (!capture) return;
    const button = ({ 1: "middle", 2: "right", 3: "x1", 4: "x2" } as const)[e.button as 1 | 2 | 3 | 4];
    if (!button) return; // clic gauche : sert à utiliser l'interface
    localCapture({ kind: "mouse", button, mods: modsOf(e) }, e);
  },
  true,
);

window.addEventListener(
  "wheel",
  (e) => {
    if (!capture || e.deltaY === 0) return;
    localCapture({ kind: "wheel", up: e.deltaY < 0, mods: modsOf(e) }, e);
  },
  { capture: true, passive: false },
);

// Secours : quand la fenêtre StreamBoard a le focus, on transmet aussi les
// entrées au moteur (il ignore celles que les hooks ont déjà reçues).
function forward(kind: "down" | "up" | "wheel", extra: Record<string, unknown>, e: KeyboardEvent | MouseEvent | WheelEvent): void {
  if (capture) return;
  invoke("local_input", { kind, mods: modsOf(e), ...extra }).catch(() => {});
}
const MOUSE: Record<number, string> = { 1: "middle", 2: "right", 3: "x1", 4: "x2" };
window.addEventListener("keydown", (e) => {
  if (![16, 17, 18, 91, 92].includes(e.keyCode)) forward("down", { key: e.keyCode }, e);
});
window.addEventListener("keyup", (e) => {
  if (![16, 17, 18, 91, 92].includes(e.keyCode)) forward("up", { key: e.keyCode }, e);
});
window.addEventListener("mousedown", (e) => {
  if (MOUSE[e.button]) forward("down", { button: MOUSE[e.button] }, e);
});
window.addEventListener("mouseup", (e) => {
  if (MOUSE[e.button]) forward("up", { button: MOUSE[e.button] }, e);
});
window.addEventListener("wheel", (e) => {
  if (e.deltaY !== 0) forward("wheel", { up: e.deltaY < 0 }, e);
});

// les boutons latéraux de la souris ne doivent pas faire « page précédente »
window.addEventListener("mouseup", (e) => {
  if (e.button === 3 || e.button === 4) e.preventDefault();
});

function onCaptured(spec: InputSpec): void {
  const c = capture;
  capture = null;
  if (!c) return;
  const existing = cfg.triggers.find((x) => sameInput(x.input, spec));
  if (existing && !(c.mode === "replace" && existing.id === c.triggerId)) {
    selTrigger = existing.id;
    tab = "shortcuts";
    flash(t("shortcuts.duplicate", { input: inputLabel(spec) }), true);
    return;
  }
  const g = "";
  const make = (gestures: Trigger["gestures"]): Trigger => ({
    id: newId(),
    input: spec,
    block: !(spec.kind === "mouse" && (spec.button === "left" || spec.button === "right")),
    gestures,
    wheel: spec.kind === "wheel" ? { notches: 1, windowMs: 500 } : null,
  });
  switch (c.mode) {
    case "new": {
      const tr =
        spec.kind === "wheel"
          ? make([{ gesture: "single", action: { type: "playSelected", group: g } }])
          : make([
              { gesture: "single", action: { type: "playSelected", group: g } },
              { gesture: "long", action: { type: "openBar", group: g } },
            ]);
      cfg.triggers.push(tr);
      selTrigger = tr.id;
      break;
    }
    case "replace": {
      const tr = cfg.triggers.find((x) => x.id === c.triggerId);
      if (tr) {
        tr.input = spec;
        tr.wheel = spec.kind === "wheel" ? tr.wheel ?? { notches: 1, windowMs: 500 } : null;
      }
      break;
    }
    case "sound":
      cfg.triggers.push(make([{ gesture: "single", action: { type: "playSound", soundId: c.soundId } }]));
      break;
    case "tirage":
      cfg.triggers.push(make([{ gesture: "single", action: { type: "playTirage", tirageId: c.tirageId } }]));
      break;
  }
  persist();
}

// ---------- rendu ----------

function render(): void {
  const focused = document.activeElement as HTMLElement | null;
  const focusKey = focused?.dataset.key;
  app.replaceChildren(sidebar(), h("main", { class: "content" }, captureBanner(), noticeBar(), page()));
  if (focusKey) {
    const el = app.querySelector<HTMLElement>(`[data-key="${focusKey}"]`);
    el?.focus();
    if (el instanceof HTMLInputElement && (el.type === "search" || el.type === "text" || el.type === "url" || el.type === "")) {
      const n = el.value.length;
      el.setSelectionRange(n, n);
    }
  }
}

function sidebar(): HTMLElement {
  const tabs: Tab[] = ["sounds", "tirages", "groups", "shortcuts", "recording"];
  const navBtn = (x: Tab) =>
    h("button", { class: `nav-item${tab === x ? " active" : ""}`, type: "button", onclick: () => ((tab = x), render()) }, t(`tab.${x}`));
  return h(
    "nav",
    { class: "sidebar", "aria-label": t("app.panels") },
    h("div", { class: "brand" }, h("img", { class: "logo", src: logoUrl, alt: "" }), "StreamBoard"),
    tabs.map(navBtn),
    h("div", { class: "spacer" }),
    h("button", { class: "btn ghost stop-all", type: "button", onclick: () => invoke("stop_all") }, "■ ", t("common.stopAll")),
    navBtn("about"),
    navBtn("settings"),
  );
}

function captureBanner(): HTMLElement | null {
  if (!capture) return null;
  return h(
    "div",
    { class: "banner capture", role: "status" },
    h("span", { class: "pulse", "aria-hidden": "true" }),
    t("capture.waiting"),
    h("button", { class: "btn ghost", type: "button", onclick: cancelCapture }, t("common.cancel")),
  );
}

function noticeBar(): HTMLElement | null {
  if (!notice) return null;
  return h("div", { class: `banner${notice.error ? " error" : ""}`, role: "status" }, notice.text);
}

function page(): HTMLElement {
  switch (tab) {
    case "shortcuts":
      return shortcutsPage();
    case "sounds":
      return soundsPage();
    case "tirages":
      return tiragesPage();
    case "recording":
      return recordingPage();
    case "groups":
      return groupsPage();
    case "about":
      return aboutPage();
    case "settings":
      return settingsPage();
  }
}

// ---------- Raccourcis ----------

function shortcutsPage(): HTMLElement {
  const trList = applyList("shortcuts", cfg.triggers, (x) => `${inputLabel(x.input)} ${triggerSummary(x)}`);
  const tr = cfg.triggers.find((x) => x.id === selTrigger) ?? cfg.triggers[0] ?? null;
  selTrigger = tr?.id ?? null;
  return h(
    "div",
    { class: "split" },
    h(
      "section",
      { class: "list" },
      h(
        "div",
        { class: "list-head" },
        h("h2", {}, t("tab.shortcuts")),
        h("button", { class: "btn primary", type: "button", onclick: () => startCapture({ mode: "new" }) }, "+ ", t("common.add")),
      ),
      cfg.triggers.length === 0 ? h("p", { class: "muted" }, t("shortcuts.empty")) : listToolbar("shortcuts", false),
      trList.total === 0 && cfg.triggers.length > 0 ? h("p", { class: "muted" }, t("list.noResult")) : null,
      trList.rows.map((x) =>
        h(
          "button",
          { class: `card${x.id === tr?.id ? " selected" : ""}`, type: "button", onclick: () => ((selTrigger = x.id), render()) },
          h("strong", {}, inputLabel(x.input)),
          h("span", { class: "muted small" }, triggerSummary(x)),
        ),
      ),
      pager("shortcuts", trList.total),
    ),
    tr ? triggerEditor(tr) : h("section", { class: "panel muted" }, t("shortcuts.hint")),
  );
}

function triggerEditor(tr: Trigger): HTMLElement {
  const isWheel = tr.input.kind === "wheel";
  const bound = new Set(tr.gestures.map((g) => g.gesture));
  const latency = bound.has("single") && (bound.has("double") || bound.has("triple"));
  return h(
    "section",
    { class: "panel" },
    h(
      "div",
      { class: "row between" },
      h("div", {}, h("div", { class: "muted small" }, t("shortcuts.trigger")), h("h3", { class: "big" }, inputLabel(tr.input))),
      h(
        "div",
        { class: "row" },
        h("button", { class: "btn outline", type: "button", onclick: () => startCapture({ mode: "replace", triggerId: tr.id }) }, "● ", t("shortcuts.recapture")),
        h(
          "button",
          {
            class: "btn danger",
            type: "button",
            onclick: () => {
              cfg.triggers = cfg.triggers.filter((x) => x.id !== tr.id);
              selTrigger = null;
              persist();
            },
          },
          t("common.delete"),
        ),
      ),
    ),
    isWheel
      ? h(
          "div",
          { class: "grid2" },
          field(t("shortcuts.notches"), numberInput(tr.wheel?.notches ?? 1, 1, 10, (v) => ((tr.wheel = { notches: v, windowMs: tr.wheel?.windowMs ?? 500 }), persist(false)), `notch-${tr.id}`)),
          field(t("shortcuts.wheelWindow"), numberInput(tr.wheel?.windowMs ?? 500, 100, 3000, (v) => ((tr.wheel = { notches: tr.wheel?.notches ?? 1, windowMs: v }), persist(false)), `wwin-${tr.id}`)),
          h("div", { class: "span2" }, gestureRow(tr, "single", t("shortcuts.wheelAction"))),
        )
      : h(
          "div",
          { class: "gesture-table" },
          h("div", { class: "th" }, t("shortcuts.gesture")),
          h("div", { class: "th" }, t("shortcuts.action")),
          GESTURES.flatMap((g) => gestureRow(tr, g, `${t(`gesture.${g}`)} · ${gestureHint(g)}`)),
        ),
    latency ? h("p", { class: "warn small" }, t("shortcuts.latencyWarn", { ms: cfg.settings.multiClickMs })) : null,
    h(
      "label",
      { class: "check" },
      h("input", { type: "checkbox", checked: tr.block, onchange: (e: Event) => ((tr.block = (e.target as HTMLInputElement).checked), persist()) }),
      t("shortcuts.block"),
    ),
  );
}

function gestureHint(g: Gesture): string {
  switch (g) {
    case "single":
      return t("gesture.hint.single", { ms: cfg.settings.longPressMs });
    case "long":
      return t("gesture.hint.long", { ms: cfg.settings.longPressMs });
    default:
      return t("gesture.hint.multi", { ms: cfg.settings.multiClickMs });
  }
}

function gestureRow(tr: Trigger, g: Gesture, label: string): HTMLElement[] {
  const binding = tr.gestures.find((x) => x.gesture === g);
  const set = (a: Action | null) => {
    tr.gestures = tr.gestures.filter((x) => x.gesture !== g);
    if (a) tr.gestures.push({ gesture: g, action: a });
    tr.gestures.sort((a, b) => GESTURES.indexOf(a.gesture) - GESTURES.indexOf(b.gesture));
    persist();
  };
  return [h("div", { class: "td" }, label), h("div", { class: "td" }, actionEditor(binding?.action ?? null, set))];
}

function actionEditor(a: Action | null, set: (a: Action | null) => void): HTMLElement {
  const types: (UiAction | "none")[] = ["none", "playSelected", "openBar", "barNext", "barPrev", "nextGroup", "prevGroup", "playSound", "playTirage", "stopAll"];
  const typeSel = h(
    "select",
    { "aria-label": t("shortcuts.action"), onchange: (e: Event) => {
      const v = (e.target as HTMLSelectElement).value as UiAction | "none";
      set(v === "none" ? null : defaultAction(v));
    } },
    types.map((x) => option(x, t(`action.${x}`), uiType(a) === x)),
  );
  let target: HTMLElement | null = null;
  if (a && (a.type === "playSelected" || a.type === "openBar" || a.type === "barStep") && cfg.settings.perShortcutGroup) {
    target = h(
      "select",
      { "aria-label": t("common.group"), onchange: (e: Event) => set({ ...a, group: (e.target as HTMLSelectElement).value }) },
      option("", t("groups.selected"), a.group === ""),
      groups().map((g) => option(g.id, g.name, g.id === a.group)),
    );
  } else if (a && a.type === "playSound") {
    target = h(
      "select",
      { "aria-label": t("common.sound"), onchange: (e: Event) => set({ type: "playSound", soundId: (e.target as HTMLSelectElement).value }) },
      cfg.sounds.map((s) => option(s.id, s.name, s.id === a.soundId)),
    );
  } else if (a && a.type === "playTirage") {
    target = h(
      "select",
      { "aria-label": t("tab.tirages"), onchange: (e: Event) => set({ type: "playTirage", tirageId: (e.target as HTMLSelectElement).value }) },
      cfg.tirages.map((x) => option(x.id, x.name, x.id === a.tirageId)),
    );
  }
  return h("div", { class: "row" }, typeSel, target);
}

// ---------- Sons ----------

let dragIndex: number | null = null;

function nameFromUrl(url: string): string {
  try {
    const last = decodeURIComponent(new URL(url).pathname.split("/").pop() ?? "");
    return last.replace(/\.[a-z0-9]+$/i, "") || t("sounds.newSound");
  } catch {
    return t("sounds.newSound");
  }
}

function nameFromPath(p: string): string {
  return (p.split(/[\\/]/).pop() ?? p).replace(/\.[a-z0-9]+$/i, "");
}

async function addFromUrl(input: HTMLInputElement): Promise<void> {
  const url = input.value.trim();
  if (!/^https?:\/\//i.test(url)) {
    flash(t("sounds.badUrl"), true);
    return;
  }
  flash(t("sounds.downloading"));
  try {
    await invoke<string>("download_url", { url });
    cfg.sounds.push({ id: newId(), createdAt: Date.now(), updatedAt: Date.now(), name: nameFromUrl(url), source: { kind: "url", url }, volume: 1, mode: "restart" });
    input.value = "";
    persist(false);
    flash(t("sounds.added"));
  } catch (e) {
    flash(t("sounds.downloadFailed", { error: String(e) }), true);
  }
}

async function addFiles(): Promise<void> {
  const picked = await open({ multiple: true, filters: [{ name: "Audio", extensions: ["mp3", "wav", "ogg", "flac", "m4a"] }] });
  if (!picked) return;
  const paths = Array.isArray(picked) ? picked : [picked];
  for (const p of paths) {
    cfg.sounds.push({ id: newId(), createdAt: Date.now() + paths.indexOf(p), updatedAt: Date.now(), name: nameFromPath(p), source: { kind: "file", path: p }, volume: 1, mode: "restart" });
  }
  persist();
}

function isPlaying(id: string): boolean {
  return playing.has(id) || playing.has(`preview:${id}`);
}

function sourceLabel(s: Sound): string {
  switch (s.source.kind) {
    case "file":
      return t("source.file");
    case "url":
      return t("source.url");
    case "recording":
      return t("source.recording");
  }
}

function shortcutsFor(pred: (a: Action) => boolean): Trigger[] {
  return cfg.triggers.filter((tr) => tr.gestures.some((g) => pred(g.action)));
}

function soundsPage(): HTMLElement {
  const url = h("input", { type: "url", placeholder: "https://…/son.mp3", "aria-label": t("sounds.fromUrl"), "data-key": "url" });
  url.addEventListener("keydown", (e) => {
    if (e.key === "Enter") addFromUrl(url);
  });
  const modes: PlayMode[] = ["restart", "overlap", "stopIfPlaying", "loop"];
  const soundList = applyList("sounds", cfg.sounds, (x) => x.name, (x) => ({ c: x.createdAt, u: x.updatedAt }));
  return h(
    "div",
    { class: "stack" },
    h(
      "div",
      { class: "row between" },
      h("h2", {}, t("tab.sounds"), h("span", { class: "muted count" }, ` ${cfg.sounds.length}`)),
      h("button", { class: "btn primary", type: "button", onclick: addFiles }, "+ ", t("sounds.addFiles")),
    ),
    h(
      "section",
      { class: "panel" },
      h("label", { class: "label" }, t("sounds.fromUrl")),
      h("div", { class: "row" }, url, h("button", { class: "btn primary", type: "button", onclick: () => addFromUrl(url) }, t("sounds.download"))),
      h("p", { class: "muted small" }, t("sounds.cacheNote")),
    ),
    cfg.sounds.length === 0 ? null : listToolbar("sounds", true),
    cfg.sounds.length === 0
      ? h("p", { class: "muted" }, t("sounds.empty"))
      : soundList.total === 0
        ? h("p", { class: "muted" }, t("list.noResult"))
        : h(
          "div",
          { class: "table sounds", role: "table" },
          h(
            "div",
            { class: "tr head", role: "row" },
            ["", t("common.name"), t("common.source"), t("tab.groups"), t("common.shortcut"), t("common.volume"), t("common.mode"), ""].map((x) =>
              h("div", { role: "columnheader" }, x),
            ),
          ),
          soundList.rows.map((s) => soundRow(s, cfg.sounds.indexOf(s), modes)),
        ),
    pager("sounds", soundList.total),
    h("p", { class: "muted small" }, isManual("sounds") ? t("sounds.orderNote") : t("list.dragDisabled")),
  );
}

function soundRow(s: Sound, i: number, modes: PlayMode[]): HTMLElement {
  const row = h(
    "div",
    {
      class: "tr",
      role: "row",
      ondragover: (e: DragEvent) => {
        e.preventDefault();
        if (e.dataTransfer) e.dataTransfer.dropEffect = "move";
        (e.currentTarget as HTMLElement).classList.add("drop-target");
      },
      ondragleave: (e: DragEvent) => (e.currentTarget as HTMLElement).classList.remove("drop-target"),
      ondrop: (e: DragEvent) => {
        e.preventDefault();
        (e.currentTarget as HTMLElement).classList.remove("drop-target");
        if (dragIndex === null || dragIndex === i) return;
        const [moved] = cfg.sounds.splice(dragIndex, 1);
        cfg.sounds.splice(i, 0, moved);
        dragIndex = null;
        persist();
      },
    },
    // seule la poignée est déplaçable : les champs et curseurs restent utilisables
    h(
      "div",
      {
        class: `handle${isManual("sounds") ? "" : " off"}`,
        title: isManual("sounds") ? t("sounds.dragHint") : t("list.dragDisabled"),
        draggable: isManual("sounds") ? "true" : "false",
        ondragstart: (e: DragEvent) => {
          dragIndex = i;
          e.dataTransfer?.setData("text/plain", String(i));
          if (e.dataTransfer) e.dataTransfer.effectAllowed = "move";
        },
      },
      "⠿",
    ),
    h("div", {}, h("input", { value: s.name, "aria-label": t("common.name"), "data-key": `name-${s.id}`, oninput: (e: Event) => ((s.name = (e.target as HTMLInputElement).value), touch(s), persist(false)) })),
    h(
      "div",
      { class: `src src-${s.source.kind}`, title: s.source.kind === "url" ? s.source.url : s.source.path },
      sourceLabel(s),
      s.createdAt || s.updatedAt
        ? h("div", { class: "date", title: `${t("common.addedOn", { d: fmtDate(s.createdAt) })} · ${t("common.updatedOn", { d: fmtDate(s.updatedAt ?? s.createdAt) })}` }, fmtDate(s.updatedAt ?? s.createdAt))
        : null,
    ),
    groupChips({ kind: "sound", id: s.id }),
    h(
      "div",
      { class: "chips" },
      shortcutsFor((a) => a.type === "playSound" && a.soundId === s.id).map((tr) =>
        h("button", { class: "chip", type: "button", onclick: () => ((tab = "shortcuts"), (selTrigger = tr.id), render()) }, inputLabel(tr.input)),
      ),
      h("button", { class: "chip add", type: "button", title: t("sounds.addShortcut"), "aria-label": t("sounds.addShortcut"), onclick: () => startCapture({ mode: "sound", soundId: s.id }) }, "+"),
    ),
    h(
      "div",
      {},
      h("input", {
        type: "range",
        min: "0",
        max: "1",
        step: "0.05",
        value: String(s.volume),
        "aria-label": t("common.volume"),
        onchange: (e: Event) => ((s.volume = Number((e.target as HTMLInputElement).value)), touch(s), persist(false)),
      }),
    ),
    h(
      "div",
      {},
      h(
        "select",
        { "aria-label": t("common.mode"), onchange: (e: Event) => ((s.mode = (e.target as HTMLSelectElement).value as PlayMode), touch(s), persist(false)) },
        modes.map((m) => option(m, t(`mode.${m}`), m === s.mode)),
      ),
    ),
    h(
      "div",
      { class: "row nowrap" },
      isPlaying(s.id)
        ? h(
            "button",
            {
              class: "icon-btn stop",
              type: "button",
              "aria-label": t("common.stop"),
              onclick: () => {
                invoke("stop_sound", { key: `preview:${s.id}` });
                invoke("stop_sound", { key: s.id });
              },
            },
            "■",
          )
        : h("button", { class: "icon-btn", type: "button", "aria-label": t("common.play"), onclick: () => invoke("preview_sound", { sound: s }) }, "▶"),
      h(
        "button",
        {
          class: "icon-btn",
          type: "button",
          "aria-label": t("common.delete"),
          onclick: () => {
            cfg.sounds = cfg.sounds.filter((x) => x.id !== s.id);
            removeFromGroups({ kind: "sound", id: s.id });
            cfg.tirages.forEach((x) => (x.soundIds = x.soundIds.filter((id) => id !== s.id)));
            persist();
          },
        },
        "✕",
      ),
    ),
  );
  return row;
}

// ---------- Tirages ----------

function tiragesPage(): HTMLElement {
  const tirList = applyList("tirages", cfg.tirages, (x) => x.name, (x) => ({ c: x.createdAt, u: x.updatedAt }));
  const tr = cfg.tirages.find((x) => x.id === selTirage) ?? cfg.tirages[0] ?? null;
  selTirage = tr?.id ?? null;
  return h(
    "div",
    { class: "split" },
    h(
      "section",
      { class: "list" },
      h(
        "div",
        { class: "list-head" },
        h("h2", {}, t("tab.tirages")),
        h(
          "button",
          {
            class: "btn primary",
            type: "button",
            onclick: () => {
              const n: Tirage = { id: newId(), createdAt: Date.now(), updatedAt: Date.now(), name: t("tirages.newName", { n: cfg.tirages.length + 1 }), soundIds: [], noRepeat: true };
              cfg.tirages.push(n);
              selTirage = n.id;
              persist();
            },
          },
          "+ ",
          t("common.new"),
        ),
      ),
      h("p", { class: "muted small" }, t("tirages.explain")),
      cfg.tirages.length > 0 ? listToolbar("tirages", true) : null,
      tirList.total === 0 && cfg.tirages.length > 0 ? h("p", { class: "muted" }, t("list.noResult")) : null,
      tirList.rows.map((x) =>
        h(
          "button",
          { class: `card${x.id === tr?.id ? " selected" : ""}`, type: "button", onclick: () => ((selTirage = x.id), render()) },
          h("strong", {}, x.name),
          h(
            "span",
            { class: "muted small" },
            t("tirages.count", { n: x.soundIds.length }),
            x.updatedAt || x.createdAt ? ` · ${t("common.updatedOn", { d: fmtDate(x.updatedAt ?? x.createdAt) })}` : "",
          ),
        ),
      ),
      pager("tirages", tirList.total),
    ),
    tr ? tirageEditor(tr) : h("section", { class: "panel muted" }, t("tirages.empty")),
  );
}

function tirageEditor(tr: Tirage): HTMLElement {
  return h(
    "section",
    { class: "panel" },
    field(t("common.name"), h("input", { value: tr.name, "data-key": `tname-${tr.id}`, oninput: (e: Event) => ((tr.name = (e.target as HTMLInputElement).value), touch(tr), persist(false)) })),
    h("div", { class: "label" }, t("tirages.sounds")),
    cfg.sounds.length === 0
      ? h("p", { class: "muted" }, t("sounds.empty"))
      : h(
          "div",
          { class: "checklist" },
          cfg.sounds.map((s) =>
            h(
              "label",
              { class: "check" },
              h("input", {
                type: "checkbox",
                checked: tr.soundIds.includes(s.id),
                onchange: (e: Event) => {
                  const on = (e.target as HTMLInputElement).checked;
                  tr.soundIds = on ? [...tr.soundIds, s.id] : tr.soundIds.filter((id) => id !== s.id);
                  touch(tr);
                  persist();
                },
              }),
              s.name,
            ),
          ),
        ),
    h(
      "label",
      { class: "check" },
      h("input", { type: "checkbox", checked: tr.noRepeat, onchange: (e: Event) => ((tr.noRepeat = (e.target as HTMLInputElement).checked), touch(tr), persist(false)) }),
      t("tirages.noRepeat"),
    ),
    h("div", { class: "field" }, h("span", { class: "label" }, t("tab.groups")), groupChips({ kind: "tirage", id: tr.id })),
    h(
      "div",
      { class: "row between top-border" },
      h(
        "div",
        { class: "chips" },
        h("span", { class: "muted small" }, t("common.shortcut"), " "),
        shortcutsFor((a) => a.type === "playTirage" && a.tirageId === tr.id).map((x) =>
          h("button", { class: "chip", type: "button", onclick: () => ((tab = "shortcuts"), (selTrigger = x.id), render()) }, inputLabel(x.input)),
        ),
        h("button", { class: "chip add", type: "button", "aria-label": t("sounds.addShortcut"), onclick: () => startCapture({ mode: "tirage", tirageId: tr.id }) }, "+"),
      ),
      h(
        "div",
        { class: "row" },
        h(
          "button",
          {
            class: "btn danger",
            type: "button",
            onclick: () => {
              cfg.tirages = cfg.tirages.filter((x) => x.id !== tr.id);
              removeFromGroups({ kind: "tirage", id: tr.id });
              cfg.triggers.forEach((x) => (x.gestures = x.gestures.filter((g) => !(g.action.type === "playTirage" && g.action.tirageId === tr.id))));
              selTirage = null;
              persist();
            },
          },
          t("common.delete"),
        ),
        h("button", { class: "btn primary", type: "button", onclick: () => invoke("play_tirage", { id: tr.id }) }, "▶ ", t("tirages.draw")),
      ),
    ),
  );
}

// ---------- Groupes ----------

let dragGroup: number | null = null;
let dragItem: number | null = null;

function itemName(it: ItemRef): string {
  return it.kind === "sound" ? cfg.sounds.find((x) => x.id === it.id)?.name ?? "?" : cfg.tirages.find((x) => x.id === it.id)?.name ?? "?";
}

function groupsPage(): HTMLElement {
  const gs = groups();
  const grpList = applyList("groups", gs, (x) => x.name);
  const g = gs.find((x) => x.id === selGroup) ?? gs[0] ?? null;
  selGroup = g?.id ?? null;
  return h(
    "div",
    { class: "split" },
    h(
      "section",
      { class: "list" },
      h(
        "div",
        { class: "list-head" },
        h("h2", {}, t("tab.groups")),
        h(
          "button",
          {
            class: "btn primary",
            type: "button",
            onclick: () => {
              const n: Group = { id: newId(), name: t("groups.newName", { n: gs.length + 1 }), active: gs.length === 0, items: [] };
              cfg.groups = [...gs, n];
              selGroup = n.id;
              persist();
            },
          },
          "+ ",
          t("common.new"),
        ),
      ),
      h("p", { class: "muted small" }, t("groups.explain")),
      gs.length > 0 ? listToolbar("groups", false) : null,
      grpList.rows.map((x) => [x, gs.indexOf(x)] as const).map(([x, i]) =>
        h(
          "div",
          {
            class: `card group-card${x.id === g?.id ? " selected" : ""}`,
            ondragover: (e: DragEvent) => e.preventDefault(),
            ondrop: (e: DragEvent) => {
              e.preventDefault();
              if (dragGroup === null || dragGroup === i) return;
              const [m] = gs.splice(dragGroup, 1);
              gs.splice(i, 0, m);
              dragGroup = null;
              persist();
            },
          },
          h(
            "div",
            { class: "row" },
            h(
              "span",
              {
                class: `handle${isManual("groups") ? "" : " off"}`,
                draggable: isManual("groups") ? "true" : "false",
                title: isManual("groups") ? t("sounds.dragHint") : t("list.dragDisabled"),
                ondragstart: (e: DragEvent) => ((dragGroup = i), e.dataTransfer?.setData("text/plain", String(i))),
              },
              "⠿",
            ),
            h("input", {
              type: "checkbox",
              checked: x.active,
              title: t("groups.showInBar"),
              "aria-label": t("groups.showInBar"),
              onchange: (e: Event) => ((x.active = (e.target as HTMLInputElement).checked), persist()),
            }),
            h(
              "button",
              { class: "link-btn", type: "button", onclick: () => ((selGroup = x.id), render()) },
              h("strong", {}, x.name),
              h("span", { class: "muted small" }, ` · ${t("groups.count", { n: x.items.length })}`),
            ),
          ),
        ),
      ),
      pager("groups", grpList.total),
    ),
    g ? groupEditor(g) : h("section", { class: "panel muted" }, t("groups.empty")),
  );
}

function groupEditor(g: Group): HTMLElement {
  const missingSounds = cfg.sounds.filter((s) => !g.items.some((x) => x.kind === "sound" && x.id === s.id));
  const missingTirages = cfg.tirages.filter((r) => !g.items.some((x) => x.kind === "tirage" && x.id === r.id));
  return h(
    "section",
    { class: "panel" },
    field(t("common.name"), h("input", { value: g.name, "data-key": `gname-${g.id}`, oninput: (e: Event) => ((g.name = (e.target as HTMLInputElement).value), persist(false)) })),
    check(t("groups.showInBar"), g.active, (v) => (g.active = v)),
    h("div", { class: "label" }, t("groups.items")),
    g.items.length === 0
      ? h("p", { class: "muted small" }, t("groups.noItems"))
      : h(
          "div",
          { class: "group-items" },
          g.items.map((it, i) =>
            h(
              "div",
              {
                class: "group-item",
                ondragover: (e: DragEvent) => e.preventDefault(),
                ondrop: (e: DragEvent) => {
                  e.preventDefault();
                  if (dragItem === null || dragItem === i) return;
                  const [m] = g.items.splice(dragItem, 1);
                  g.items.splice(i, 0, m);
                  dragItem = null;
                  persist();
                },
              },
              h("span", { class: "handle", draggable: "true", ondragstart: (e: DragEvent) => ((dragItem = i), e.dataTransfer?.setData("text/plain", String(i))) }, "⠿"),
              h("span", { class: "kind" }, it.kind === "tirage" ? "⚄" : "♪"),
              h("span", { class: "grow" }, itemName(it)),
              h(
                "button",
                { class: "icon-btn", type: "button", "aria-label": t("groups.removeFrom", { name: g.name }), onclick: () => (g.items.splice(i, 1), persist()) },
                "✕",
              ),
            ),
          ),
        ),
    h(
      "div",
      { class: "row wrap" },
      h(
        "select",
        {
          "aria-label": t("groups.add"),
          onchange: (e: Event) => {
            const v = (e.target as HTMLSelectElement).value;
            if (!v) return;
            const [kind, id] = v.split(":") as ["sound" | "tirage", string];
            g.items.push({ kind, id });
            persist();
          },
        },
        option("", t("groups.add"), true),
        missingSounds.length ? h("optgroup", { label: t("tab.sounds") }, missingSounds.map((s) => option(`sound:${s.id}`, s.name, false))) : null,
        missingTirages.length ? h("optgroup", { label: t("tab.tirages") }, missingTirages.map((r) => option(`tirage:${r.id}`, r.name, false))) : null,
      ),
      h("div", { class: "spacer" }),
      h(
        "button",
        {
          class: "btn danger",
          type: "button",
          onclick: () => {
            cfg.groups = groups().filter((x) => x.id !== g.id);
            cfg.triggers.forEach((tr) =>
              tr.gestures.forEach((b) => {
                const a = b.action;
                if ((a.type === "playSelected" || a.type === "openBar" || a.type === "barStep") && a.group === g.id) a.group = "";
              }),
            );
            selGroup = null;
            persist();
          },
        },
        t("common.delete"),
      ),
    ),
  );
}

// ---------- À propos ----------

function linkBtn(label: string, url: string): HTMLElement {
  return h("button", { class: "btn outline", type: "button", onclick: () => openUrl(url).catch((e) => flash(String(e), true)) }, label);
}

function aboutPage(): HTMLElement {
  return h(
    "div",
    { class: "stack" },
    h("h2", {}, t("tab.about")),
    h(
      "section",
      { class: "panel about" },
      h("div", { class: "row" }, h("img", { class: "about-logo", src: logoUrl, alt: "" }), h("div", {}, h("h3", { class: "big" }, "StreamBoard Desktop"), h("p", { class: "muted" }, t("about.version", { v: appVersion || "…" })))),
      h("p", {}, t("about.description")),
      h("p", { class: "muted small" }, t("about.author")),
      h(
        "div",
        { class: "row wrap" },
        linkBtn("GitHub", "https://github.com/BKNadir/Streamboard-desktop"),
        linkBtn(t("about.releases"), "https://github.com/BKNadir/Streamboard-desktop/releases"),
        h("button", { class: "btn primary", type: "button", onclick: () => openUrl("https://ko-fi.com/bknadir") }, t("about.kofi")),
      ),
      h("p", { class: "muted small" }, t("about.tech")),
    ),
  );
}

// ---------- Enregistrement ----------

function recordingPage(): HTMLElement {
  return h(
    "div",
    { class: "stack" },
    h("h2", {}, t("tab.recording")),
    h("section", { class: "panel" }, h("p", {}, t("recording.soon")), h("p", { class: "muted small" }, t("recording.soonDetail"))),
  );
}

// ---------- Paramètres ----------

function field(label: string, control: HTMLElement): HTMLElement {
  return h("label", { class: "field" }, h("span", { class: "label" }, label), control);
}

function numberInput(value: number, min: number, max: number, set: (v: number) => void, key: string): HTMLInputElement {
  return h("input", {
    type: "number",
    min: String(min),
    max: String(max),
    value: String(value),
    "data-key": key,
    onchange: (e: Event) => {
      const v = Math.min(max, Math.max(min, Number((e.target as HTMLInputElement).value) || min));
      set(v);
    },
  });
}

function check(label: string, value: boolean, set: (v: boolean) => void): HTMLElement {
  return h("label", { class: "check" }, h("input", { type: "checkbox", checked: value, onchange: (e: Event) => (set((e.target as HTMLInputElement).checked), persist()) }), label);
}

function choiceValue(c: DeviceChoice): string {
  return c.use === "device" ? `device:${c.name}` : c.use;
}

function deviceSelect(label: string, value: DeviceChoice, list: string[], systemDefault: string | null | undefined, set: (v: DeviceChoice) => void): HTMLElement {
  const current = choiceValue(value);
  const missing = value.use === "device" && !list.includes(value.name);
  return field(
    label,
    h(
      "select",
      {
        onchange: (e: Event) => {
          const v = (e.target as HTMLSelectElement).value;
          set(v === "default" ? { use: "default" } : v === "off" ? { use: "off" } : { use: "device", name: v.slice("device:".length) });
          persist();
        },
      },
      option("default", systemDefault ? t("settings.systemDefaultNamed", { name: systemDefault }) : t("settings.systemDefault"), current === "default"),
      option("off", t("settings.notUsed"), current === "off"),
      h("optgroup", { label: t("settings.devices") }, list.map((d) => option(`device:${d}`, d, current === `device:${d}`))),
      missing && value.use === "device" ? option(current, `${value.name} (${t("settings.missing")})`, true) : null,
    ),
  );
}

function rangeField(label: string, value: number, set: (v: number) => void, min = 0, max = 1): HTMLElement {
  return field(
    `${label} · ${Math.round(value * 100)} %`,
    h("input", { type: "range", min: String(min), max: String(max), step: "0.05", value: String(value), onchange: (e: Event) => (set(Number((e.target as HTMLInputElement).value)), persist()) }),
  );
}

/** Cartes en 2 colonnes, dans l'ordre d'origine (1 | 2, 3 | 4, 5…), sans trou vertical. */
function cardsGrid(cards: HTMLElement[]): HTMLElement {
  return h(
    "div",
    { class: "cards" },
    h("div", { class: "col" }, cards.filter((_, i) => i % 2 === 0)),
    h("div", { class: "col" }, cards.filter((_, i) => i % 2 === 1)),
  );
}

function settingsPage(): HTMLElement {
  const s = cfg.settings;
  const a = s.audio;
  const autoClose = [0, 2000, 4000, 6000, 10000];
  return h(
    "div",
    { class: "stack" },
    h("h2", {}, t("tab.settings")),
    cardsGrid([
      h(
        "section",
        { class: "panel" },
        h("h3", {}, t("settings.general")),
        check(t("settings.launchAtStartup"), s.launchAtStartup, (v) => (s.launchAtStartup = v)),
        check(t("settings.startHidden"), s.startHidden, (v) => (s.startHidden = v)),
        check(t("settings.closeToTray"), s.closeToTray, (v) => (s.closeToTray = v)),
        check(t("settings.checkUpdates"), s.checkUpdates, (v) => (s.checkUpdates = v)),
        field(
          t("settings.language"),
          h(
            "select",
            { onchange: (e: Event) => ((s.language = (e.target as HTMLSelectElement).value), setLanguage(s.language), persist()) },
            LANGUAGES.map((l) => option(l.code, l.name, l.code === s.language)),
          ),
        ),
      ),
      h(
        "section",
        { class: "panel" },
        h("h3", {}, t("settings.audio")),
        deviceSelect(t("settings.input"), a.input, devices.inputs, devices.defaultInput, (v) => (a.input = v)),
        deviceSelect(t("settings.output"), a.output, devices.outputs, devices.defaultOutput, (v) => (a.output = v)),
        deviceSelect(t("settings.monitor"), a.monitor, devices.outputs, devices.defaultOutput, (v) => (a.monitor = v)),
        a.output.use === "off" && a.monitor.use === "off" ? h("p", { class: "warn small" }, t("settings.noOutputWarn")) : null,
        sameOutput(a.output, a.monitor) ? h("p", { class: "muted small" }, t("settings.sameOutputNote")) : null,
        deviceSelect(t("settings.capture"), a.capture, devices.inputs, devices.defaultInput, (v) => (a.capture = v)),
        h("p", { class: "muted small" }, t("settings.micNote")),
        rangeField(t("settings.volumeSounds"), a.volumeSounds, (v) => (a.volumeSounds = v)),
        rangeField(t("settings.volumeMonitor"), a.volumeMonitor, (v) => (a.volumeMonitor = v)),
      ),
      h(
        "section",
        { class: "panel" },
        h("h3", {}, t("settings.bar")),
        h("div", { class: "label" }, t("settings.position")),
        (["floating", "top", "bottom"] as const).map((p) =>
          h(
            "label",
            { class: "check" },
            h("input", { type: "radio", name: "bar-pos", checked: s.bar.position === p, onchange: () => ((s.bar.position = p), persist()) }),
            t(`position.${p}`),
          ),
        ),
        h("p", { class: "muted small" }, t("settings.dockedNote")),
        h(
          "button",
          { class: `btn ${moveMode ? "primary" : "outline"}`, type: "button", onclick: () => invoke("bar_move_mode", { on: !moveMode }) },
          moveMode ? t("common.cancel") : s.bar.position === "floating" ? t("settings.placeBar") : t("settings.previewBar"),
        ),
        check(t("settings.dimScreen"), s.bar.dimScreen, (v) => (s.bar.dimScreen = v)),
        s.bar.dimScreen ? rangeField(t("settings.dimOpacity"), s.bar.dimOpacity, (v) => (s.bar.dimOpacity = v), 0.1, 0.9) : null,
        field(
          `${t("settings.textScale")} · ${Math.round((s.bar.textScale ?? 1) * 100)} %`,
          h("input", {
            type: "range",
            min: "0.8",
            max: "2",
            step: "0.1",
            value: String(s.bar.textScale),
            onchange: (e: Event) => ((s.bar.textScale = Number((e.target as HTMLInputElement).value)), persist()),
          }),
        ),
        field(
          t("settings.autoClose"),
          h(
            "select",
            { onchange: (e: Event) => ((s.bar.autoCloseMs = Number((e.target as HTMLSelectElement).value)), persist()) },
            autoClose.map((ms) => option(String(ms), ms === 0 ? t("settings.never") : t("settings.afterSeconds", { n: ms / 1000 }), ms === s.bar.autoCloseMs)),
          ),
        ),
        h(
          "div",
          { class: "grid2" },
          field(t("settings.longPressMs"), numberInput(s.longPressMs, 150, 2000, (v) => ((s.longPressMs = v), persist()), "longms")),
          field(t("settings.multiClickMs"), numberInput(s.multiClickMs, 100, 800, (v) => ((s.multiClickMs = v), persist()), "multims")),
        ),
      ),
      h(
        "section",
        { class: "panel" },
        h("h3", {}, t("tab.groups")),
        check(t("settings.perShortcutGroup"), !!s.perShortcutGroup, (v) => (s.perShortcutGroup = v)),
        h("p", { class: "muted small" }, t("settings.perShortcutGroupNote")),
      ),
      h(
        "section",
        { class: "panel" },
        h("h3", {}, t("settings.cache")),
        h("code", { class: "path" }, cacheInfo?.dir ?? "…"),
        h("p", {}, cacheInfo ? t("settings.cacheStats", { n: cacheInfo.count, size: formatBytes(cacheInfo.bytes) }) : ""),
        h(
          "div",
          { class: "row wrap" },
          h("button", { class: "btn outline", type: "button", onclick: () => cacheInfo && openPath(cacheInfo.dir).catch((e) => flash(String(e), true)) }, t("settings.openFolder")),
          h(
            "button",
            {
              class: "btn outline",
              type: "button",
              onclick: async () => {
                const dir = await open({ directory: true });
                if (typeof dir === "string") {
                  s.cacheDir = dir;
                  persist();
                  window.setTimeout(refreshCache, 400);
                }
              },
            },
            t("settings.changeFolder"),
          ),
          s.cacheDir ? h("button", { class: "btn ghost", type: "button", onclick: () => ((s.cacheDir = null), persist(), window.setTimeout(refreshCache, 400)) }, t("settings.defaultFolder")) : null,
          h(
            "button",
            {
              class: "btn danger",
              type: "button",
              onclick: async () => {
                await invoke("clear_cache").catch((e) => flash(String(e), true));
                await refreshCache();
              },
            },
            t("settings.clearCache"),
          ),
        ),
      ),
      h(
        "section",
        { class: "panel" },
        h("h3", {}, t("settings.config")),
        h("p", { class: "muted small" }, t("settings.configNote")),
        h(
          "div",
          { class: "row wrap" },
          h(
            "button",
            {
              class: "btn primary",
              type: "button",
              onclick: async () => {
                const path = await save({ defaultPath: "StreamBoard.streamboard", filters: [{ name: "StreamBoard", extensions: ["streamboard", "json"] }] });
                if (!path) return;
                await invoke("export_config", { path }).then(() => flash(t("settings.exported"))).catch((e) => flash(String(e), true));
              },
            },
            t("settings.export"),
          ),
          h(
            "button",
            {
              class: "btn outline",
              type: "button",
              onclick: async () => {
                const path = await open({ filters: [{ name: "StreamBoard", extensions: ["streamboard", "json"] }] });
                if (typeof path !== "string") return;
                try {
                  cfg = await invoke<Config>("import_config", { path });
                  setLanguage(cfg.settings.language);
                  flash(t("settings.imported"));
                } catch (e) {
                  flash(String(e), true);
                }
              },
            },
            t("settings.import"),
          ),
        ),
      )
    ]),
  );
}

function sameOutput(a: DeviceChoice, b: DeviceChoice): boolean {
  const name = (c: DeviceChoice) => (c.use === "device" ? c.name : c.use === "default" ? devices.defaultOutput ?? "default" : null);
  const x = name(a);
  return x !== null && x === name(b);
}

async function refreshCache(): Promise<void> {
  cacheInfo = await invoke<CacheInfo>("cache_info");
  render();
}

// ---------- démarrage ----------

async function boot(): Promise<void> {
  cfg = await ready<Config>("get_config");
  setLanguage(cfg.settings.language);
  render();
  appVersion = await getVersion().catch(() => "");
  devices = await invoke("list_audio_devices");
  await refreshCache();
  await listen<InputSpec>("capture-result", (e) => onCaptured(e.payload));
  await listen<string[]>("playing", (e) => {
    playing = new Set(e.payload);
    if (tab === "sounds") render();
  });
  await listen<boolean>("move-mode", (e) => {
    moveMode = e.payload;
    render();
  });
  await listen<Config>("config-changed", (e) => {
    cfg = e.payload;
    render();
  });
}

boot().catch((e) => {
  app.textContent = String(e);
});
