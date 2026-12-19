// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, within } from "@testing-library/svelte";
import { tick } from "svelte";
import { appearance } from "../../appearance.svelte";
import { t } from "../../i18n.svelte";
import SidebarRecordPicker from "./SidebarRecordPicker.svelte";

const api = vi.hoisted(() => ({
  setSidebarRecordSize: vi.fn(async () => {}),
  setSidebarRecordFade: vi.fn(async () => {}),
}));
vi.mock("../../api", () => ({ api }));

afterEach(async () => {
  cleanup();
  await appearance.setSidebarRecordSize("large");
  await appearance.setSidebarRecordFade("long");
  vi.clearAllMocks();
});

const group = (name: string) => screen.getByRole("radiogroup", { name });
const preview = () => document.querySelector(".well .row-mark");

describe("SidebarRecordPicker", () => {
  it("previews the record as chosen, and stores each choice", async () => {
    render(SidebarRecordPicker, { playing: false, onerror: vi.fn() });
    // The preview is a picture: the choices carry the words.
    expect(document.querySelector(".well")?.getAttribute("aria-hidden")).toBe("true");
    expect(preview()?.querySelector(".np-mark")).toBeTruthy();
    expect(preview()?.classList.contains("medium")).toBe(false);
    expect(preview()?.classList.contains("held")).toBe(false);

    const size = group(t("settings.sidebarRecordSize.label"));
    await fireEvent.click(within(size).getByRole("radio", { name: t("settings.opt.recordSize.medium") }));
    const fade = group(t("settings.sidebarRecordFade.label"));
    await fireEvent.click(within(fade).getByRole("radio", { name: t("settings.opt.recordFade.medium") }));
    await tick();

    expect(api.setSidebarRecordSize).toHaveBeenCalledWith("medium");
    expect(api.setSidebarRecordFade).toHaveBeenCalledWith("medium");
    expect(preview()?.classList.contains("medium")).toBe(true);
    expect(preview()?.classList.contains("held")).toBe(true);
  });

  it("hands a failed save to onerror and keeps the stored choice", async () => {
    const onerror = vi.fn();
    render(SidebarRecordPicker, { playing: false, onerror });
    api.setSidebarRecordFade.mockRejectedValueOnce(new Error("disk full"));
    const fade = group(t("settings.sidebarRecordFade.label"));
    await fireEvent.click(within(fade).getByRole("radio", { name: t("settings.opt.recordFade.medium") }));
    await vi.waitFor(() => expect(onerror).toHaveBeenCalledWith(new Error("disk full")));
    expect(appearance.sidebarRecordFade).toBe("long");
  });
});
