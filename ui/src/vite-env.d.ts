/// <reference types="vite/client" />

/// Release notes up to this build's version, newest first (`ui/vite.config.ts`).
declare module "virtual:release-notes" {
  const entries: import("./lib/api").ReleaseEntry[];
  export default entries;
}
