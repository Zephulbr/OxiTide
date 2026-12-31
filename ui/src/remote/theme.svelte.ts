import { keep, readKept } from "./kept";

/// The page's look, light or dark: the phone's own (spec §6.5), unless this phone holds one in *Remote settings*
/// (RM2-D35). Reactive, so the cover's palette is analysed again for the right room.
export type Look = "dark" | "light";
export type ThemeChoice = "phone" | Look;

const KEY = "oxi.theme";

function kept(): ThemeChoice {
  const found = readKept(KEY);
  return found === "dark" || found === "light" ? found : "phone";
}

class RemoteTheme {
  choice = $state<ThemeChoice>(kept());
  /// What the phone itself is set to.
  phone = $state<Look>("dark");

  get current(): Look {
    return this.choice === "phone" ? this.phone : this.choice;
  }

  choose(choice: ThemeChoice) {
    this.choice = choice;
    keep(KEY, choice);
    this.show();
  }

  /// Puts it on the root, where the tokens are.
  show() {
    document.documentElement.dataset.theme = this.current;
    document.documentElement.style.colorScheme = this.current;
  }
}

export const theme = new RemoteTheme();

/// Follows `prefers-color-scheme` and puts the look on the root (the page CSP forbids the inline boot script the
/// desktop shell uses).
export function followSystemTheme() {
  const query = window.matchMedia("(prefers-color-scheme: dark)");
  const apply = () => {
    theme.phone = query.matches ? "dark" : "light";
    theme.show();
  };
  apply();
  query.addEventListener("change", apply);
}
