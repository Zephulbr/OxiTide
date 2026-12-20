// The going-back gate's page (1.2.1, plan P-2): a root of its own, so nothing
// in App.svelte runs and nothing calls a command the gate does not register.
import { mount } from "svelte";
import GoingBack from "./GoingBack.svelte";
import "../styles/tokens.css";
import "../styles/modes.css";
import "../styles/themes.css";
import "../styles/fonts.css";
import "../app.css";
import "../styles/rack.css";
import "../styles/forced-colors.css";
import { installNativeMenuSuppression } from "../lib/nativeContextMenu";
import { i18n } from "../lib/i18n.svelte";
import { LANGUAGE_STORAGE_KEY, readLanguageMirror, systemLanguage } from "../lib/language.svelte";

installNativeMenuSuppression();

/// The language the app last showed (the webview's mirror, not the config),
/// or the system's when there is none.
function gateLanguage(): string {
  let saved: string | null = null;
  try {
    saved = localStorage.getItem(LANGUAGE_STORAGE_KEY);
  } catch {
    // Unreadable storage: the system's language.
  }
  return saved ? readLanguageMirror() : systemLanguage();
}

async function boot() {
  const code = gateLanguage();
  if (code !== "en") await i18n.setLanguage(code);
  document.documentElement.lang = i18n.locale;
  return mount(GoingBack, { target: document.getElementById("going-back")! });
}

export default boot();
