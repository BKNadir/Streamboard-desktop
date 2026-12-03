import fr from "./locales/fr.json";
import en from "./locales/en.json";
import es from "./locales/es.json";
import it from "./locales/it.json";
import de from "./locales/de.json";
import nl from "./locales/nl.json";

type Dict = Record<string, string>;

export const LANGUAGES: { code: string; name: string }[] = [
  { code: "fr", name: "Français" },
  { code: "en", name: "English" },
  { code: "es", name: "Español" },
  { code: "it", name: "Italiano" },
  { code: "de", name: "Deutsch" },
  { code: "nl", name: "Nederlands" },
];

const DICTS: Record<string, Dict> = { fr, en, es, it, de, nl };
let current: Dict = fr;

export function setLanguage(code: string): void {
  current = DICTS[code] ?? fr;
  document.documentElement.lang = DICTS[code] ? code : "fr";
}

/** Traduit une clé ; `{nom}` est remplacé par vars.nom. Repli : anglais puis la clé. */
export function t(key: string, vars: Record<string, string | number> = {}): string {
  const raw = current[key] ?? en[key as keyof typeof en] ?? key;
  return raw.replace(/\{(\w+)\}/g, (_, k: string) => String(vars[k] ?? ""));
}
