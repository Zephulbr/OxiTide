// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";

const mocks = vi.hoisted(() => ({
  openUrl: vi.fn(async () => {}),
  api: {
    authBegin: vi.fn(),
    authComplete: vi.fn(),
    getKeyringStatus: vi.fn(),
    authDeepLinkAvailable: vi.fn(),
  },
}));

vi.mock("@tauri-apps/plugin-opener", () => ({ openUrl: mocks.openUrl }));
vi.mock("../lib/api", () => ({ api: mocks.api }));

import Login from "./Login.svelte";

beforeEach(() => {
  mocks.api.getKeyringStatus.mockResolvedValue({ persistent: true });
  mocks.api.authDeepLinkAvailable.mockResolvedValue(true);
});

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

describe("the full-screen login", () => {
  it("shows TIDAL's title and the browser button", () => {
    render(Login, { props: { onLogin: vi.fn() } });
    expect(screen.getByRole("heading", { name: "Sign in to TIDAL" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Log in with TIDAL" })).toBeTruthy();
  });

  it("shows the session-expired message in place of the title", () => {
    render(Login, { props: { onLogin: vi.fn(), message: "Session expired — sign in to continue" } });
    expect(screen.getByRole("heading", { name: "Session expired — sign in to continue" })).toBeTruthy();
    expect(screen.queryByRole("heading", { name: "Sign in to TIDAL" })).toBeNull();
  });

  it("shows an error from a failed sign-in", () => {
    render(Login, { props: { onLogin: vi.fn(), authError: "the redirect was not recognised" } });
    expect(screen.getByText("the redirect was not recognised")).toBeTruthy();
  });

  it("opens the browser for the deep-link sign-in and waits for it", async () => {
    mocks.api.authBegin.mockResolvedValue({ url: "https://login.tidal.example/authorize" });
    render(Login, { props: { onLogin: vi.fn() } });
    await fireEvent.click(screen.getByRole("button", { name: "Log in with TIDAL" }));
    await waitFor(() => expect(mocks.openUrl).toHaveBeenCalledWith("https://login.tidal.example/authorize"));
    expect(mocks.api.authBegin).toHaveBeenCalledWith("deep");
    expect(screen.getByRole("button", { name: "Cancel" })).toBeTruthy();
  });

  it("completes a paste-back sign-in and reports it to the app", async () => {
    mocks.api.authBegin.mockResolvedValue({ url: "https://login.tidal.example/authorize" });
    mocks.api.authComplete.mockResolvedValue({});
    const onLogin = vi.fn();
    render(Login, { props: { onLogin } });
    await fireEvent.click(screen.getByRole("button", { name: "Browser didn't open the app?" }));
    await fireEvent.click(within(document.body).getByRole("button", { name: "Open browser (paste-back)" }));
    await waitFor(() => expect(mocks.api.authBegin).toHaveBeenCalledWith("paste"));
    const input = screen.getByPlaceholderText("Paste the redirect URL") as HTMLInputElement;
    await fireEvent.input(input, { target: { value: "tidal://login/auth?code=abc" } });
    await fireEvent.click(screen.getByRole("button", { name: "Complete login" }));
    await waitFor(() => expect(onLogin).toHaveBeenCalledOnce());
    expect(mocks.api.authComplete).toHaveBeenCalledWith("tidal://login/auth?code=abc");
  });

  it("offers paste-back only in a build without the tidal:// link (a preview)", async () => {
    mocks.api.authDeepLinkAvailable.mockResolvedValue(false);
    render(Login, { props: { onLogin: vi.fn() } });
    await screen.findByRole("button", { name: "Open browser (paste-back)" });
    expect(screen.queryByRole("button", { name: "Log in with TIDAL" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Browser didn't open the app?" })).toBeNull();
    expect(screen.getByPlaceholderText("Paste the redirect URL")).toBeTruthy();
  });
});
