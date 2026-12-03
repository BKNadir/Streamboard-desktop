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
import "./overlay.css";
import logoUrl from "./assets/logo.svg";
import { h } from "./dom";
import { setLanguage, t } from "./i18n";
import type { BarPayload, Config } from "./types";

const root = document.getElementById("bar-root")!;
const VISIBLE = 7;

async function syncLanguage(): Promise<void> {
  const cfg = await ready<Config>("get_config");
  setLanguage(cfg.settings.language);
}

function render({ view, position }: BarPayload): void {
  root.className = `pos-${position}`;
  if (!view.open) {
    root.replaceChildren();
    return;
  }
  const n = view.items.length;
  const half = Math.floor(VISIBLE / 2);
  const slots: HTMLElement[] = [];
  if (n === 0) {
    slots.push(h("span", { class: "empty" }, t("bar.empty")));
  } else {
    const count = Math.min(VISIBLE, n);
    const start = n <= VISIBLE ? 0 : view.sel - half;
    for (let k = 0; k < count; k++) {
      const i = n <= VISIBLE ? k : (((start + k) % n) + n) % n;
      const item = view.items[i];
      const dist = Math.abs(i - view.sel);
      slots.push(
        h(
          "button",
          {
            class: `item${i === view.sel ? " sel" : ""}`,
            type: "button",
            style: `opacity:${i === view.sel ? 1 : Math.max(0.35, 1 - Math.min(dist, half) * 0.2)}`,
            onclick: () => invoke("bar_pick", { index: i }),
          },
          h("span", { class: "code" }, item.code),
          h("span", { class: "name" }, item.name),
        ),
      );
    }
  }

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

  const handle =
    position === "floating"
      ? h("div", { class: "handle", title: t("bar.move"), onpointerdown: startDrag }, "⠿")
      : null;

  const bar = h(
    "section",
    { class: "bar", "aria-label": t("bar.label") },
    handle,
    h("img", { class: "logo", src: logoUrl, alt: "" }),
    h("div", { class: "brand" }, h("strong", {}, "StreamBoard"), h("span", { class: "muted" }, view.group || t("common.allSounds"))),
    h("div", { class: "strip" }, slots),
  );

  // collée en haut : la recherche s'ouvre sous la barre
  root.replaceChildren(...(position === "top" ? [bar, search] : [search, bar]).filter((x): x is HTMLElement => !!x));
}

// déplacement de la barre flottante
function startDrag(e: PointerEvent): void {
  const el = e.currentTarget as HTMLElement;
  el.setPointerCapture(e.pointerId);
  const x0 = e.screenX;
  const y0 = e.screenY;
  invoke("bar_drag_start");
  const move = (ev: PointerEvent) => invoke("bar_drag", { dx: ev.screenX - x0, dy: ev.screenY - y0 });
  const up = () => {
    el.removeEventListener("pointermove", move);
    el.removeEventListener("pointerup", up);
    invoke("bar_drag_end");
  };
  el.addEventListener("pointermove", move);
  el.addEventListener("pointerup", up);
}

async function boot(): Promise<void> {
  await syncLanguage();
  render(await invoke<BarPayload>("get_bar_state"));
  let wasOpen = false;
  await listen<BarPayload>("bar-state", async (e) => {
    if (e.payload.view.open && !wasOpen) await syncLanguage();
    wasOpen = e.payload.view.open;
    render(e.payload);
  });
}

boot();
