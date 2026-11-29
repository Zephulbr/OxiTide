import { describe, expect, it } from "vitest";
import type { EngineEvent, PlaybackState } from "./api";
import { applyEvent, emptyState } from "./player.svelte";

const CAST = { device_id: "txt-den", device_name: "Den" };

function stateEvent(patch: Partial<PlaybackState>): EngineEvent {
  const { error: _error, error_code: _code, queue: _queue, ...base } = emptyState();
  return { type: "state", ...base, ...patch } as EngineEvent;
}

describe("the player's state while casting", () => {
  it("clears `cast` when a state event leaves it off", () => {
    const state = emptyState();
    applyEvent(state, stateEvent({ cast: { ...CAST } }));
    expect(state.cast).toEqual(CAST);
    // Absent on the wire while not casting.
    applyEvent(state, stateEvent({}));
    expect(state.cast).toBeUndefined();
  });

  it("keeps the same object while the device is the same", () => {
    const state = emptyState();
    applyEvent(state, stateEvent({ cast: { ...CAST } }));
    const first = state.cast;
    applyEvent(state, stateEvent({ cast: { ...CAST }, playing: true }));
    expect(state.cast).toBe(first);
    applyEvent(state, stateEvent({ cast: { device_id: "txt-2", device_name: "Kitchen" } }));
    expect(state.cast?.device_name).toBe("Kitchen");
  });

  it("leaves the engine's cast errors to the cast's notices", () => {
    const state = emptyState();
    for (const code of ["cast_lost", "cast_not_responding", "cast_server_error"]) {
      applyEvent(state, { type: "error", code, message: "device went away" } as EngineEvent);
    }
    expect(state.error).toBe("");
    applyEvent(state, { type: "error", code: "playback", message: "bad stream" } as EngineEvent);
    expect(state.error).toBe("bad stream");
  });
});
