// @vitest-environment jsdom
import { afterEach, describe, expect, it } from "vitest";
import { cleanup, fireEvent, render, waitFor } from "@testing-library/svelte";
import type { SourceInfo } from "../api";
import { sources } from "../sources.svelte";
import Cover from "./Cover.svelte";

/// The desktop runtime's asset URLs, as the webview builds them.
function withDesktopRuntime() {
  (globalThis as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__ = {
    convertFileSrc: (path: string, protocol = "asset") => `${protocol}://localhost/${encodeURIComponent(path)}`,
  };
}

function local(state: SourceInfo["state"], activity: SourceInfo["activity"]): SourceInfo {
  return {
    key: "local",
    kind: "local",
    name: "Local",
    state,
    activity,
    caps: { search: true, library: true, favorites: true, lyrics: false, artwork: true, tag_editing: false },
  };
}

afterEach(() => {
  cleanup();
  delete (globalThis as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__;
});

describe("Cover", () => {
  it("retries a library cover that failed, once a source settles again", async () => {
    withDesktopRuntime();
    const { container } = render(Cover, { uuid: "local:abc", size: 320, alt: "x" });
    const img = container.querySelector("img");
    expect(img).not.toBeNull();
    await fireEvent.error(img!);
    expect(container.querySelector("img")).toBeNull();

    sources.apply([local("ready", { kind: "none" })]);
    await waitFor(() => expect(container.querySelector("img")).not.toBeNull());
  });

  it("leaves a failed TIDAL cover alone when a source settles", async () => {
    withDesktopRuntime();
    const { container } = render(Cover, { uuid: "0f8fad5b-d9cb-469f-a165-70867728950e", size: 320 });
    await fireEvent.error(container.querySelector("img")!);
    sources.apply([local("ready", { kind: "none" })]);
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(container.querySelector("img")).toBeNull();
  });
});
