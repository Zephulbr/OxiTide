import { readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { defineConfig, type Plugin } from "vite";
import { svelte } from "@sveltejs/vite-plugin-svelte";
import { workspaceVersion } from "../scripts/release/check-version.mjs";
import { loadEntries } from "../scripts/release/notes.mjs";

const REPO_ROOT = fileURLToPath(new URL("..", import.meta.url));
const NOTES_DIR = join(REPO_ROOT, "docs", "release-notes");

/// `virtual:release-notes`: every release's notes up to this build's version,
/// parsed by the same code as the updater manifest (update flow spec, UF-D6).
/// What's new after an update and Settings → Release notes read it. Notes
/// change at release time, so a dev server picks an edit up on restart.
function releaseNotes(): Plugin {
  const id = "virtual:release-notes";
  const resolved = `\0${id}`;
  return {
    name: "oxitide-release-notes",
    resolveId: (source) => (source === id ? resolved : null),
    load(source) {
      if (source !== resolved) return null;
      const version = workspaceVersion(readFileSync(join(REPO_ROOT, "Cargo.toml"), "utf8"));
      return `export default ${JSON.stringify(loadEntries(NOTES_DIR, version))};`;
    },
  };
}

export default defineConfig({
  plugins: [svelte(), releaseNotes()],
  clearScreen: false,
  server: { port: 1420, strictPort: true },
  build: {
    rollupOptions: {
      // The desktop shell plus the phone remote page (Track 11), served by
      // the app's LAN server from the same embedded dist, and the going-back
      // gate's page (1.2.1), a root of its own that loads none of the app.
      input: {
        main: fileURLToPath(new URL("./index.html", import.meta.url)),
        remote: fileURLToPath(new URL("./remote.html", import.meta.url)),
        goingBack: fileURLToPath(new URL("./going-back.html", import.meta.url)),
      },
    },
  },
  // Component tests mount Svelte in jsdom, which needs the client runtime
  // rather than the server build Vitest would otherwise resolve.
  resolve: process.env.VITEST ? { conditions: ["browser"] } : undefined,
});
