import en from "./locales/en.json";
import ja from "./locales/ja.json";

export type SupportedLanguage = "en" | "ja";

const dictionaries: Record<SupportedLanguage, typeof en> = {
  en,
  ja,
};

export function getDictionary(lang: SupportedLanguage) {
  return dictionaries[lang] || dictionaries.en;
}
