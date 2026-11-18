import { describe, expect, it } from "vitest";
import { backupReasonKey, canTurnOff, movedKeys, onCount, type SourceRef } from "./sourceSettings";

const tidal = (state: SourceRef["state"]): SourceRef => ({ key: "tidal", state });
const local = (state: SourceRef["state"]): SourceRef => ({ key: "local", state });

describe("sources on", () => {
  it("counts every state but disabled, so a source that needs setup is on (V2-D36)", () => {
    expect(onCount([tidal("ready"), local("needs_setup")])).toBe(2);
    expect(onCount([tidal("signed_out"), local("disabled")])).toBe(1);
    expect(onCount([])).toBe(0);
  });

  it("locks the switch of the last source that is on, and frees the others", () => {
    expect(canTurnOff([tidal("ready"), local("ready")], "tidal")).toBe(true);
    expect(canTurnOff([tidal("ready"), local("disabled")], "tidal")).toBe(false);
    expect(canTurnOff([tidal("disabled"), local("ready")], "tidal")).toBe(false);
    expect(canTurnOff([tidal("ready"), local("disabled")], "local")).toBe(false);
    expect(canTurnOff([tidal("ready")], "missing")).toBe(false);
  });
});

describe("moving a source", () => {
  it("swaps a source with its neighbour, up or down", () => {
    expect(movedKeys(["tidal", "local"], "local", -1)).toEqual(["local", "tidal"]);
    expect(movedKeys(["tidal", "local"], "tidal", 1)).toEqual(["local", "tidal"]);
  });

  it("does nothing at either end of the list", () => {
    expect(movedKeys(["tidal", "local"], "tidal", -1)).toBeNull();
    expect(movedKeys(["tidal", "local"], "local", 1)).toBeNull();
  });

  it("does not change the list it is given", () => {
    const keys = ["tidal", "local", "jellyfin"];
    movedKeys(keys, "jellyfin", -1);
    expect(keys).toEqual(["tidal", "local", "jellyfin"]);
  });

  it("returns null for a key that is not in the list", () => {
    expect(movedKeys(["tidal"], "local", 1)).toBeNull();
  });
});

describe("backup reasons", () => {
  it("maps each reason the library writes to its own label key", () => {
    const keys = [
      "daily",
      "migration",
      "migration-1x",
      "forget-missing",
      "m3u-import",
      "restore",
      "playlist-delete",
      "carry-over",
      "source-remove",
    ].map((reason) => backupReasonKey(reason));
    expect(new Set(keys).size).toBe(9);
    expect(backupReasonKey("source-remove")).toBe("settings.backups.reason.sourceRemove");
  });

  it("reads an unknown or missing reason as unknown, never as the raw code", () => {
    expect(backupReasonKey("from-the-future")).toBe("settings.backups.reason.unknown");
    expect(backupReasonKey(null)).toBe("settings.backups.reason.unknown");
    expect(backupReasonKey("toString")).toBe("settings.backups.reason.unknown");
  });
});
