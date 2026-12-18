import { beforeEach, describe, expect, it, vi } from "vitest";

const { getConfigProblem, openConfigFolder } = vi.hoisted(() => ({
  getConfigProblem: vi.fn(),
  openConfigFolder: vi.fn(),
}));
vi.mock("./api", () => ({ api: { getConfigProblem, openConfigFolder } }));

import { configProblemMessage, showConfigProblem } from "./configProblem";
import type { Toasts } from "./toasts.svelte";

function fakeToasts() {
  const show = vi.fn<Toasts["show"]>(() => 1);
  return { toasts: { toasts: [], show, dismiss: vi.fn() } as Toasts, show };
}

describe("config problem notice", () => {
  beforeEach(() => {
    getConfigProblem.mockReset();
    openConfigFolder.mockReset();
  });

  it("names the kept file and the broken line", () => {
    const text = configProblemMessage({
      message: "invalid escape sequence",
      line: 3,
      backup: "C:\\Users\\me\\AppData\\Roaming\\OxiTide\\config\\config.toml.bak",
    });
    expect(text).toContain("default settings");
    expect(text).toContain("config.toml.bak");
    expect(text).toContain("line 3, invalid escape sequence");
  });

  it("works without a line or a backup", () => {
    const text = configProblemMessage({ message: "unexpected end", line: null, backup: null });
    expect(text).toContain("default settings");
    expect(text).toContain("The problem: unexpected end");
    expect(text).not.toContain("line");
  });

  it("shows an error toast with an open-folder action when startup set the file aside", async () => {
    getConfigProblem.mockResolvedValue({ message: "bad", line: 1, backup: "C:\\x\\config.toml.bak" });
    openConfigFolder.mockResolvedValue(undefined);
    const { toasts, show } = fakeToasts();
    await showConfigProblem(toasts);
    expect(show).toHaveBeenCalledTimes(1);
    const [message, options] = show.mock.calls[0];
    expect(message).toContain("C:\\x\\config.toml.bak");
    expect(options?.severity).toBe("error");
    options?.action?.run();
    expect(openConfigFolder).toHaveBeenCalledTimes(1);
  });

  it("stays quiet when the file was read, or the call fails", async () => {
    const { toasts, show } = fakeToasts();
    getConfigProblem.mockResolvedValue(null);
    await showConfigProblem(toasts);
    getConfigProblem.mockRejectedValue(new Error("no backend"));
    await showConfigProblem(toasts);
    expect(show).not.toHaveBeenCalled();
  });
});
