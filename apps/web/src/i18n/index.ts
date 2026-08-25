/**
 * Translations, with English as the floor.
 *
 * Every dictionary is merged over English rather than used on its own. A key a
 * translator has not reached yet renders the English string, which is readable;
 * without the merge it would render `undefined`, which is not. That property is
 * what makes it safe to ship a language before every last string is done.
 *
 * The set of languages is validated on the server too — an account cannot
 * store a language no build can render, which would leave someone staring at a
 * blank interface with no way to change it back.
 */

import de from "./locales/de.json";
import en from "./locales/en.json";
import es from "./locales/es.json";
import fr from "./locales/fr.json";
import ja from "./locales/ja.json";
import ko from "./locales/ko.json";
import pt from "./locales/pt.json";
import zh from "./locales/zh.json";

export type SupportedLanguage =
  | "en"
  | "ja"
  | "zh"
  | "ko"
  | "es"
  | "fr"
  | "de"
  | "pt";

export type Dictionary = typeof en;

/** In the order a language picker should list them. */
export const LANGUAGES: Array<{
  code: SupportedLanguage;
  /** The language's name in itself — nobody looks for "Japanese". */
  label: string;
}> = [
  { code: "en", label: "English" },
  { code: "ja", label: "日本語" },
  { code: "zh", label: "中文" },
  { code: "ko", label: "한국어" },
  { code: "es", label: "Español" },
  { code: "fr", label: "Français" },
  { code: "de", label: "Deutsch" },
  { code: "pt", label: "Português" },
];

const raw: Record<SupportedLanguage, unknown> = { en, ja, zh, ko, es, fr, de, pt };

/**
 * Merge `override` over `base`, key by key, all the way down.
 *
 * A partial translation therefore fills in from English at whatever depth the
 * gap is, rather than an untranslated section replacing a whole branch.
 */
function mergeDeep<T>(base: T, override: unknown): T {
  if (
    typeof base !== "object" ||
    base === null ||
    Array.isArray(base) ||
    typeof override !== "object" ||
    override === null ||
    Array.isArray(override)
  ) {
    // A leaf: the translation wins when it exists at all.
    return (override === undefined ? base : (override as T));
  }

  const result: Record<string, unknown> = { ...(base as Record<string, unknown>) };
  for (const [key, value] of Object.entries(override as Record<string, unknown>)) {
    // Keys the English dictionary does not have are dropped rather than
    // carried through: they are almost always a stale key from a rename, and
    // passing them along would hide the rename instead of surfacing it.
    if (key in result) {
      result[key] = mergeDeep(result[key], value);
    }
  }
  return result as T;
}

// Built once at module load: the merge is not free, and the dictionaries are
// static.
const dictionaries = Object.fromEntries(
  (Object.keys(raw) as SupportedLanguage[]).map((code) => [
    code,
    code === "en" ? en : mergeDeep(en, raw[code]),
  ]),
) as Record<SupportedLanguage, Dictionary>;

export function isSupported(value: string): value is SupportedLanguage {
  return value in dictionaries;
}

export function getDictionary(lang: string): Dictionary {
  return isSupported(lang) ? dictionaries[lang] : dictionaries.en;
}

/**
 * A BCP 47 tag for `Intl`, which needs a region for dates and currency.
 *
 * The regions are the ones the platform actually targets: `zh-CN` rather than
 * `zh-TW`, `pt-BR` rather than `pt-PT`, because those are the markets with
 * exchanges the catalog covers.
 */
export function localeFor(lang: string): string {
  switch (lang) {
    case "ja":
      return "ja-JP";
    case "zh":
      return "zh-CN";
    case "ko":
      return "ko-KR";
    case "es":
      return "es-ES";
    case "fr":
      return "fr-FR";
    case "de":
      return "de-DE";
    case "pt":
      return "pt-BR";
    default:
      return "en-US";
  }
}

/**
 * The best supported match for the browser's preferred languages.
 *
 * Used only before the user has chosen: once an account has a language, that
 * is what is shown on every device, which is the point of storing it.
 */
const LANGUAGE_KEY = "aureon.language";

/**
 * The language this device was told to use, if it was told.
 *
 * Separate from the account's stored language, which only exists once
 * somebody has signed in. Without a device-level preference the only way to
 * change the interface before signing in is to change the browser's own
 * language, which is a much larger hammer than the job needs.
 */
export function storedLanguage(): SupportedLanguage | null {
  try {
    const raw = window.localStorage.getItem(LANGUAGE_KEY);
    return raw && isSupported(raw) ? raw : null;
  } catch {
    // Private browsing, or storage disabled.
    return null;
  }
}

export function storeLanguage(language: SupportedLanguage): void {
  try {
    window.localStorage.setItem(LANGUAGE_KEY, language);
  } catch {
    // The choice still applies for this session.
  }
}

/**
 * Which language to open in.
 *
 * A device preference beats the browser's list, because it was set
 * deliberately and the browser's was not. An account's own language beats
 * both once there is one — that is the point of storing it per account.
 */
export function detectLanguage(
  preferred: readonly string[] = navigator.languages ?? [],
): SupportedLanguage {
  const chosen = storedLanguage();
  if (chosen) return chosen;

  for (const tag of preferred) {
    const base = tag.split("-")[0].toLowerCase();
    if (isSupported(base)) return base;
  }
  return "en";
}

/**
 * How much of a language is actually translated, as a fraction.
 *
 * Exposed so the language picker can be honest about a partial translation
 * rather than presenting every option as equally finished.
 */
export function coverage(lang: SupportedLanguage): number {
  if (lang === "en") return 1;

  let total = 0;
  let translated = 0;

  const walk = (base: unknown, override: unknown) => {
    if (typeof base !== "object" || base === null || Array.isArray(base)) {
      total += 1;
      if (override !== undefined) translated += 1;
      return;
    }
    for (const [key, value] of Object.entries(base as Record<string, unknown>)) {
      const next =
        typeof override === "object" && override !== null
          ? (override as Record<string, unknown>)[key]
          : undefined;
      walk(value, next);
    }
  };

  walk(en, raw[lang]);
  return total === 0 ? 1 : translated / total;
}

/**
 * Languages the *server* writes content in.
 *
 * Distinct from the UI language, and deliberately narrower. Interface chrome
 * is a fixed list of strings that can be translated once; an AI explanation,
 * an alert sentence, and a news query are generated per request, and the
 * server composes those in English or Japanese only.
 *
 * Pretending otherwise would be worse than the gap it papers over: a Spanish
 * interface returning English explanations is a visible, explicable
 * limitation, whereas machine-translating a risk warning on the way out is a
 * quiet way to change what it says.
 */
export type ContentLanguage = "en" | "ja";

/** The content language to request for a given interface language. */
export function contentLanguageFor(lang: string): ContentLanguage {
  return lang === "ja" ? "ja" : "en";
}
