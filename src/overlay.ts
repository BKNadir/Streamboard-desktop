import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import "./overlay.css";
import { h } from "./dom";
import { setLanguage, t } from "./i18n";
import type { BarPayload, Config } from "./types";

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

const root = document.getElementById("bar-root")!;
import logoUrl from "./assets/logo.svg";

/** Flottante : 3 sons de chaque côté. Collée (île) : 2 de chaque côté. */
const VISIBLE_FLOATING = 7;
const VISIBLE_DOCKED = 5;
let lastSel: number | null = null;
let lastGroup: string | null = null;
/** Position choisie pendant le placement, enregistrée seulement avec « Enregistrer ». */
let pending: { x: number; y: number } | null = null;

async function syncLanguage(): Promise<void> {
  const cfg = await ready<Config>("get_config");
  setLanguage(cfg.settings.language);
}

/** Indices affichés : le son sélectionné toujours au centre, la liste tourne autour. */
function slots(n: number, sel: number, visible: number): { index: number; offset: number }[] {
  if (n === 0) return [];
  const count = Math.min(visible, n);
  const before = Math.floor((count - 1) / 2);
  const out: { index: number; offset: number }[] = [];
  for (let k = -before; k < count - before; k++) {
    out.push({ index: (((sel + k) % n) + n) % n, offset: k });
  }
  return out;
}

function render(p: BarPayload): void {
  const { view, bar, moveMode } = p;
  document.documentElement.style.setProperty("--s", String(bar.textScale || 1));
  root.className = `pos-${bar.position}${moveMode ? " moving" : ""}`;
  if (!view.open && !moveMode) {
    root.replaceChildren();
    lastSel = null;
    return;
  }

  // sens de défilement pour l'animation (la liste glisse, la sélection reste au centre)
  const n = view.items.length;
  let slide = "";
  if (lastSel !== null && lastGroup === view.group && n > 1 && lastSel !== view.sel) {
    const fwd = (view.sel - lastSel + n) % n === 1;
    const back = (lastSel - view.sel + n) % n === 1;
    slide = fwd ? " slide-next" : back ? " slide-prev" : "";
  }
  lastSel = view.sel;
  lastGroup = view.group;

  const items =
    n === 0
      ? [h("span", { class: "empty" }, t("bar.empty"))]
      : slots(n, view.sel, bar.position === "floating" ? VISIBLE_FLOATING : VISIBLE_DOCKED).map(({ index, offset }) =>
          h(
            "div",
            { class: `item${offset === 0 ? " sel" : ""}`, style: `opacity:${offset === 0 ? 1 : Math.max(0.3, 1 - Math.abs(offset) * 0.22)}` },
            h("span", { class: "code" }, view.items[index].code),
            h("span", { class: "name" }, `${view.items[index].kind === "tirage" ? "⚄ " : ""}${view.items[index].name}`),
          ),
        );

  const search = view.searching
    ? h(
        "div",
        { class: "search", role: "status" },
        h("span", { class: "muted" }, t("bar.code")),
        h("span", { class: "digits" }, view.code.padEnd(2, "_")),
        h("span", { class: view.found ? "match" : "muted" }, view.found ? view.items[view.sel]?.name ?? "" : t("bar.noMatch")),
        h("span", { class: "kbd" }, t("bar.escCancel")),
      )
    : null;

  // flottante : le look d'origine (logo, nom, groupe) ; collée : île compacte
  const brand =
    bar.position === "floating"
      ? [
          h("img", { class: "logo", src: logoUrl, alt: "" }),
          h("div", { class: "brand" }, h("strong", {}, "StreamBoard"), h("span", { class: "muted" }, view.label || t("groups.selected"))),
        ]
      : [];
  const barEl = h(
    "section",
    { class: "bar", "aria-label": t("bar.label") },
    brand,
    h("div", { class: `strip${slide}` }, items),
  );

  const parts =
    bar.position === "floating"
      ? [floatingCard(p, slide)]
      : (bar.position === "top" ? [barEl, search] : [search, barEl]).filter((x): x is HTMLElement => !!x);
  const wrap = h("div", { class: "wrap" }, parts);
  if (bar.position === "floating") {
    wrap.style.left = `${bar.floatX * 100}%`;
    wrap.style.top = `${bar.floatY * 100}%`;
  }

  const layers: HTMLElement[] = [];
  if (bar.dimScreen && !moveMode) {
    layers.push(h("div", { class: "dim", style: `opacity:${bar.dimOpacity}` }));
  }
  layers.push(wrap);
  if (moveMode) {
    const floating = bar.position === "floating";
    pending = null;
    const cancel = () => invoke("bar_move_mode", { on: false });
    layers.push(
      h(
        "div",
        { class: "move-help", onpointerdown: (e: Event) => e.stopPropagation() },
        h("span", {}, floating ? t("bar.moveHelp") : t("bar.moveDocked")),
        floating
          ? h(
              "button",
              {
                type: "button",
                class: "primary",
                onclick: async () => {
                  if (pending) await invoke("bar_set_position", pending);
                  cancel();
                },
              },
              t("bar.save"),
            )
          : null,
        h("button", { type: "button", onclick: cancel }, floating ? t("common.cancel") : t("bar.close")),
      ),
    );
    if (floating) enableDrag(wrap);
    // un clic en dehors de la barre annule
    root.onpointerdown = (e) => {
      if (e.target === root) cancel();
    };
  } else {
    root.onpointerdown = null;
  }
  root.replaceChildren(...layers);
}

/** Mode flottant : la carte verticale d'origine (en-tête, code, liste, aide, minuterie). */
function floatingCard(p: BarPayload, slide: string): HTMLElement {
  const { view, bar } = p;
  const n = view.items.length;
  const rows =
    n === 0
      ? [h("div", { class: "empty" }, t("bar.empty"))]
      : slots(n, view.sel, VISIBLE_FLOATING).map(({ index, offset }) =>
          h(
            "div",
            { class: `row${offset === 0 ? " sel" : ""}`, style: `opacity:${offset === 0 ? 1 : Math.max(0.3, 1 - Math.abs(offset) * 0.22)}` },
            h("span", { class: "code" }, view.items[index].code),
            h("span", { class: "name" }, `${view.items[index].kind === "tirage" ? "⚄ " : ""}${view.items[index].name}`),
          ),
        );
  const codeText = view.searching ? view.code.padEnd(2, "_") : "";
  return h(
    "section",
    { class: "card", "aria-label": t("bar.label") },
    h(
      "header",
      { class: "card-head" },
      h("img", { class: "logo", src: logoUrl, alt: "" }),
      h("strong", {}, "StreamBoard"),
      h("span", { class: "muted" }, `· ${view.label || t("groups.selected")}`),
    ),
    h(
      "div",
      { class: "card-code" },
      h("div", { class: "label" }, t("bar.codeLabel")),
      h(
        "div",
        { class: `code-box${view.searching ? " active" : ""}` },
        view.searching ? h("span", { class: "digits" }, codeText) : h("span", { class: "placeholder" }, t("bar.codePlaceholder")),
        view.searching ? h("span", { class: view.found ? "match" : "muted" }, view.found ? view.items[view.sel]?.name ?? "" : t("bar.noMatch")) : null,
      ),
    ),
    h("div", { class: `list${slide}` }, rows),
    h(
      "footer",
      { class: "hints" },
      h("span", { class: "kbd" }, t("bar.hintWheel")),
      h("span", { class: "kbd" }, t("bar.hintCode")),
      h("span", { class: "kbd" }, t("bar.hintEnter")),
      h("span", { class: "kbd" }, t("bar.escCancel")),
    ),
    bar.autoCloseMs > 0 ? h("div", { class: "timer", style: `animation-duration:${bar.autoCloseMs}ms` }) : null,
  );
}

// placement de la barre flottante (mode « placer la barre » seulement)
function enableDrag(wrap: HTMLElement): void {
  wrap.classList.add("draggable");
  wrap.addEventListener("pointerdown", (e) => {
    e.stopPropagation();
    wrap.setPointerCapture(e.pointerId);
    const startX = e.clientX;
    const startY = e.clientY;
    const left = wrap.offsetLeft;
    const top = wrap.offsetTop;
    const move = (ev: PointerEvent) => {
      wrap.style.left = `${left + ev.clientX - startX}px`;
      wrap.style.top = `${top + ev.clientY - startY}px`;
    };
    const up = () => {
      wrap.removeEventListener("pointermove", move);
      wrap.removeEventListener("pointerup", up);
      pending = { x: wrap.offsetLeft / window.innerWidth, y: wrap.offsetTop / window.innerHeight };
    };
    wrap.addEventListener("pointermove", move);
    wrap.addEventListener("pointerup", up);
  });
}

async function boot(): Promise<void> {
  await syncLanguage();
  render(await ready<BarPayload>("get_bar_state"));
  let wasOpen = false;
  await listen<BarPayload>("bar-state", async (e) => {
    const open = e.payload.view.open || e.payload.moveMode;
    if (open && !wasOpen) await syncLanguage();
    wasOpen = open;
    render(e.payload);
  });
}

boot();
