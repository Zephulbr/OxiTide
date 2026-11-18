// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/svelte";
import { afterEach, describe, expect, it, vi } from "vitest";
import { api, type LocalTrackFile } from "../api";
import { formatNumber } from "../format";
import { t } from "../i18n.svelte";
import LocalInfoPanel from "./LocalInfoPanel.svelte";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const flac: LocalTrackFile = {
  path: "D:\\Music\\Alpha\\one.flac",
  connected: true,
  volume_label: "SOLO",
  badge: "usb",
  size_bytes: 23_400_000,
  format: { codec: "flac", sample_rate: 96_000, bit_depth: 24, channels: 2, bitrate_kbps: null },
  duration_secs: 200,
  copies: 2,
};

function reveal() {
  return screen.getByRole("button", { name: t("menu.showInFolder") }) as HTMLButtonElement;
}

describe("LocalInfoPanel", () => {
  it("shows a connected file: its path, drive, format line, size, duration and copies", async () => {
    vi.spyOn(api, "localTrackFile").mockResolvedValue(flac);
    render(LocalInfoPanel, { props: { track: "local:f3k9a" } });

    expect(await screen.findByText("D:\\Music\\Alpha\\one.flac")).toBeTruthy();
    expect(screen.getByText("SOLO")).toBeTruthy();
    expect(screen.getByText(t("onboarding.badgeUsb"))).toBeTruthy();
    expect(screen.getByText(t("localInfo.connected"))).toBeTruthy();
    expect(screen.getByText("FLAC · 96 kHz · 24-bit")).toBeTruthy();
    expect(screen.getByText("23.4 MB")).toBeTruthy();
    expect(screen.getByText("3:20")).toBeTruthy();
    expect(screen.getByText(t("localInfo.copiesCount", { count: 2 }))).toBeTruthy();
    expect(screen.queryByText(t("localInfo.bitrate"))).toBeNull();
    expect(reveal().disabled).toBe(false);
  });

  it("shows the bitrate row when the file has one", async () => {
    vi.spyOn(api, "localTrackFile").mockResolvedValue({
      ...flac,
      format: { codec: "aac", sample_rate: 44_100, bit_depth: null, channels: 2, bitrate_kbps: 256 },
    });
    render(LocalInfoPanel, { props: { track: "local:f3k9a" } });
    expect(await screen.findByText(t("format.kbps", { kbps: formatNumber(256) }))).toBeTruthy();
    expect(screen.getByText("AAC · 256 kbps")).toBeTruthy();
  });

  it("says a drive that is away has no path, and disables Show in folder with the reason", async () => {
    vi.spyOn(api, "localTrackFile").mockResolvedValue({
      ...flac,
      path: null,
      connected: false,
      volume_label: null,
      badge: "this_pc",
    });
    render(LocalInfoPanel, { props: { track: "local:f3k9a" } });

    expect(await screen.findByText(t("player.notConnected"))).toBeTruthy();
    expect(screen.getByText(t("localInfo.unknownDrive"))).toBeTruthy();
    expect(screen.getByText(t("onboarding.badgeThisPc"))).toBeTruthy();
    expect(screen.getByText(t("localInfo.driveAway"))).toBeTruthy();
    expect(reveal().disabled).toBe(true);
    expect(screen.getByText("23.4 MB"), "the size is still shown").toBeTruthy();
  });

  it("asks the source to reveal the file", async () => {
    vi.spyOn(api, "localTrackFile").mockResolvedValue(flac);
    const show = vi.spyOn(api, "localShowInFolder").mockResolvedValue(undefined);
    render(LocalInfoPanel, { props: { track: "local:f3k9a" } });
    await fireEvent.click(await screen.findByRole("button", { name: t("menu.showInFolder") }));
    expect(show).toHaveBeenCalledWith("local:f3k9a");
  });

  it("shows a refusal from the reveal, translated where the app knows it", async () => {
    vi.spyOn(api, "localTrackFile").mockResolvedValue(flac);
    vi.spyOn(api, "localShowInFolder").mockRejectedValue("the file is no longer on its drive");
    render(LocalInfoPanel, { props: { track: "local:f3k9a" } });
    await fireEvent.click(await screen.findByRole("button", { name: t("menu.showInFolder") }));
    expect(await screen.findByText(t("localInfo.fileGone"))).toBeTruthy();
  });

  it("shows a failed read, translated where the app knows it", async () => {
    vi.spyOn(api, "localTrackFile").mockRejectedValue("the local library is still opening");
    render(LocalInfoPanel, { props: { track: "local:f3k9a" } });
    expect(await screen.findByText(t("local.error.opening"))).toBeTruthy();
  });
});
