// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import type { ComponentProps } from "svelte";
import type { LocalRootDto, SourceInfo } from "../lib/api";

const mocks = vi.hoisted(() => ({
  api: {
    setSourceEnabled: vi.fn(),
    localAddFolder: vi.fn(),
    localRoots: vi.fn(),
    finishOnboarding: vi.fn(),
    getKeyringStatus: vi.fn(),
    authBegin: vi.fn(),
    authComplete: vi.fn(),
  },
}));

vi.mock("../lib/api", () => ({ api: mocks.api }));
vi.mock("@tauri-apps/plugin-opener", () => ({ openUrl: vi.fn(async () => {}) }));

import Onboarding from "./Onboarding.svelte";

function source(key: string, state: SourceInfo["state"]): SourceInfo {
  return {
    key,
    kind: key === "tidal" ? "tidal" : "local",
    name: key,
    state,
    activity: { kind: "none" },
    caps: { search: false, library: false, favorites: false, lyrics: false, artwork: false, tag_editing: false },
  };
}

/// A fresh install: both sources are on, neither is set up.
const fresh = () => [source("tidal", "signed_out"), source("local", "needs_setup")];

function root(overrides: Partial<LocalRootDto> = {}): LocalRootDto {
  return {
    id: "root-1",
    path: "E:\\Music",
    volume_label: "Music drive",
    badge: "usb",
    available: true,
    track_count: 0,
    volume_id: "win-guid:Volume{1}",
    drive_markable: false,
    drive_marked: false,
    ...overrides,
  };
}

type Props = ComponentProps<typeof Onboarding>;

function renderOnboarding(overrides: Partial<Props> = {}) {
  const props: Props = {
    sources: fresh(),
    tidalSignedIn: false,
    onTidalSignedIn: vi.fn(),
    onSources: vi.fn(),
    onDone: vi.fn(),
    ...overrides,
  };
  return { props, ...render(Onboarding, { props }) };
}

async function continueFromChoice() {
  await fireEvent.click(screen.getByRole("button", { name: "Continue" }));
}

beforeEach(() => {
  mocks.api.getKeyringStatus.mockResolvedValue({ persistent: true });
  mocks.api.localRoots.mockResolvedValue([]);
});

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

describe("onboarding: choose", () => {
  it("starts with the sources that are on, both for a fresh install", () => {
    renderOnboarding();
    expect((screen.getByRole("checkbox", { name: "TIDAL" }) as HTMLInputElement).checked).toBe(true);
    expect((screen.getByRole("checkbox", { name: "Local music" }) as HTMLInputElement).checked).toBe(true);
    expect(screen.getByRole("heading", { name: "Set up OxiTide" })).toBeTruthy();
  });

  it("needs at least one source, and says so", async () => {
    renderOnboarding();
    await fireEvent.click(screen.getByRole("checkbox", { name: "TIDAL" }));
    await fireEvent.click(screen.getByRole("checkbox", { name: "Local music" }));
    expect((screen.getByRole("button", { name: "Continue" }) as HTMLButtonElement).disabled).toBe(true);
    expect(screen.getByText("Choose at least one source to continue.")).toBeTruthy();
  });

  it("disables an unchosen source through the source setter, then shows Local's step", async () => {
    const after = [source("tidal", "disabled"), source("local", "needs_setup")];
    mocks.api.setSourceEnabled.mockResolvedValue(after);
    const { props } = renderOnboarding();
    await fireEvent.click(screen.getByRole("checkbox", { name: "TIDAL" }));
    await continueFromChoice();
    await waitFor(() => expect(props.onSources).toHaveBeenCalledWith(after));
    expect(mocks.api.setSourceEnabled).toHaveBeenCalledOnce();
    expect(mocks.api.setSourceEnabled).toHaveBeenCalledWith("tidal", false);
    expect(await screen.findByRole("heading", { name: "Your music folders" })).toBeTruthy();
  });

  it("switches a chosen source on before it switches the others off", async () => {
    mocks.api.setSourceEnabled.mockResolvedValue(fresh());
    renderOnboarding({ sources: [source("tidal", "ready"), source("local", "disabled")] });
    await fireEvent.click(screen.getByRole("checkbox", { name: "TIDAL" }));
    await fireEvent.click(screen.getByRole("checkbox", { name: "Local music" }));
    await continueFromChoice();
    await waitFor(() => expect(mocks.api.setSourceEnabled).toHaveBeenCalledTimes(2));
    expect(mocks.api.setSourceEnabled.mock.calls).toEqual([
      ["local", true],
      ["tidal", false],
    ]);
  });
});

describe("onboarding: TIDAL's step", () => {
  it("shows the shared sign-in, and continues once TIDAL is signed in", async () => {
    mocks.api.setSourceEnabled.mockResolvedValue(fresh());
    const { props, rerender } = renderOnboarding();
    await fireEvent.click(screen.getByRole("checkbox", { name: "Local music" }));
    await continueFromChoice();
    expect(await screen.findByRole("heading", { name: "Sign in to TIDAL" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Log in with TIDAL" })).toBeTruthy();

    await rerender({ ...props, tidalSignedIn: true });
    expect(screen.getByText("Signed in to TIDAL.")).toBeTruthy();
    await fireEvent.click(screen.getByRole("button", { name: "Continue" }));
    expect(await screen.findByRole("heading", { name: "You're set up" })).toBeTruthy();
  });

  it("leaves TIDAL for later with Skip, and Back returns to the choice", async () => {
    mocks.api.setSourceEnabled.mockResolvedValue(fresh());
    renderOnboarding();
    await continueFromChoice();
    expect(await screen.findByRole("heading", { name: "Sign in to TIDAL" })).toBeTruthy();
    await fireEvent.click(screen.getByRole("button", { name: "Back" }));
    expect(screen.getByRole("heading", { name: "Set up OxiTide" })).toBeTruthy();
  });
});

describe("onboarding: Local's step", () => {
  async function onLocalStep(): Promise<void> {
    mocks.api.setSourceEnabled.mockResolvedValue(fresh());
    renderOnboarding();
    await fireEvent.click(screen.getByRole("checkbox", { name: "TIDAL" }));
    await continueFromChoice();
    await screen.findByRole("heading", { name: "Your music folders" });
  }

  it("adds a folder from the picker and shows its badge; Start needs one", async () => {
    await onLocalStep();
    expect(screen.getByText("No folders yet. Add one to start.")).toBeTruthy();
    expect((screen.getByRole("button", { name: "Start" }) as HTMLButtonElement).disabled).toBe(true);

    mocks.api.localAddFolder.mockResolvedValue(root());
    mocks.api.localRoots.mockResolvedValue([root()]);
    await fireEvent.click(screen.getByRole("button", { name: "Add folder" }));
    expect(await screen.findByText("Music drive")).toBeTruthy();
    expect(screen.getByText("USB drive")).toBeTruthy();
    expect((screen.getByRole("button", { name: "Start" }) as HTMLButtonElement).disabled).toBe(false);
  });

  it("names a folder on this PC as such", async () => {
    await onLocalStep();
    mocks.api.localAddFolder.mockResolvedValue(root({ badge: "this_pc", volume_label: null, path: "C:\\Music" }));
    mocks.api.localRoots.mockResolvedValue([root({ badge: "this_pc", volume_label: null, path: "C:\\Music" })]);
    await fireEvent.click(screen.getByRole("button", { name: "Add folder" }));
    expect(await screen.findByText("This PC")).toBeTruthy();
    expect(screen.getByText("C:\\Music")).toBeTruthy();
  });

  it("does nothing when the picker is cancelled", async () => {
    await onLocalStep();
    mocks.api.localAddFolder.mockResolvedValue(null);
    await fireEvent.click(screen.getByRole("button", { name: "Add folder" }));
    await waitFor(() => expect(mocks.api.localAddFolder).toHaveBeenCalledOnce());
    expect(mocks.api.localRoots).toHaveBeenCalledOnce();
    expect(screen.getByText("No folders yet. Add one to start.")).toBeTruthy();
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("shows why a folder was refused", async () => {
    await onLocalStep();
    mocks.api.localAddFolder.mockRejectedValue("a network share cannot be a library folder");
    await fireEvent.click(screen.getByRole("button", { name: "Add folder" }));
    expect((await screen.findByRole("alert")).textContent).toContain("a network share cannot be a library folder");
  });

  it("Start with a folder finishes the setup", async () => {
    await onLocalStep();
    mocks.api.localAddFolder.mockResolvedValue(root());
    mocks.api.localRoots.mockResolvedValue([root()]);
    await fireEvent.click(screen.getByRole("button", { name: "Add folder" }));
    await screen.findByText("Music drive");
    await fireEvent.click(screen.getByRole("button", { name: "Start" }));
    expect(await screen.findByRole("heading", { name: "You're set up" })).toBeTruthy();
  });
});

describe("onboarding: skipping and Done", () => {
  it("returns to the choice when every chosen source is skipped", async () => {
    mocks.api.setSourceEnabled.mockResolvedValue(fresh());
    renderOnboarding();
    await continueFromChoice();
    await fireEvent.click(await screen.findByRole("button", { name: "Skip, set up later" }));
    await fireEvent.click(await screen.findByRole("button", { name: "Skip, set up later" }));
    expect(await screen.findByRole("heading", { name: "Set up OxiTide" })).toBeTruthy();
    expect(mocks.api.finishOnboarding).not.toHaveBeenCalled();
  });

  // TIDAL alone: Local is unchosen, so TIDAL's step is the last one and Done follows it.
  async function toDoneWithTidalOnly(overrides: Partial<Props> = {}) {
    mocks.api.setSourceEnabled.mockResolvedValue(fresh());
    const rendered = renderOnboarding({ tidalSignedIn: true, ...overrides });
    await fireEvent.click(screen.getByRole("checkbox", { name: "Local music" }));
    await continueFromChoice();
    await fireEvent.click(await screen.findByRole("button", { name: "Continue" }));
    return rendered;
  }

  it("Done finishes the setup and hands over once", async () => {
    mocks.api.finishOnboarding.mockResolvedValue(undefined);
    const { props } = await toDoneWithTidalOnly();
    expect(await screen.findByRole("heading", { name: "You're set up" })).toBeTruthy();
    await fireEvent.click(screen.getByRole("button", { name: "Done" }));
    await waitFor(() => expect(props.onDone).toHaveBeenCalledOnce());
    expect(mocks.api.finishOnboarding).toHaveBeenCalledOnce();
  });

  it("keeps the setup open when finishing fails", async () => {
    mocks.api.finishOnboarding.mockRejectedValue("disk full");
    const { props } = await toDoneWithTidalOnly();
    await fireEvent.click(await screen.findByRole("button", { name: "Done" }));
    expect((await screen.findByRole("alert")).textContent).toContain("disk full");
    expect(props.onDone).not.toHaveBeenCalled();
  });
});
