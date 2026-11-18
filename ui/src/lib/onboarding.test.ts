import { describe, expect, it } from "vitest";
import {
  canContinueChoice,
  enablementChanges,
  firstStep,
  nextStep,
  previousStep,
  stepOrder,
  type SetupProgress,
  type SetupStep,
} from "./onboarding";

const tidal: SetupStep = { kind: "source", source: "tidal" };
const local: SetupStep = { kind: "source", source: "local" };
const choose: SetupStep = { kind: "choose" };
const done: SetupStep = { kind: "done" };

function progress(chosen: SetupProgress["chosen"], finished: SetupProgress["done"] = {}): SetupProgress {
  return { chosen, done: finished };
}

describe("the setup steps", () => {
  it("runs the chosen sources in the shipped order, whatever order they were chosen in", () => {
    expect(stepOrder(["local", "tidal"])).toEqual(["tidal", "local"]);
    expect(stepOrder(["local"])).toEqual(["local"]);
    expect(stepOrder([])).toEqual([]);
  });

  it("starts at the first chosen source, or at the choice when none is chosen", () => {
    expect(firstStep(["local", "tidal"])).toEqual(tidal);
    expect(firstStep(["local"])).toEqual(local);
    expect(firstStep([])).toEqual(choose);
  });

  it("goes from the choice to the first step, then source to source", () => {
    expect(nextStep(progress(["tidal", "local"]), choose)).toEqual(tidal);
    expect(nextStep(progress(["tidal", "local"]), tidal)).toEqual(local);
  });

  it("finishes after the last source when a source was set up", () => {
    expect(nextStep(progress(["tidal", "local"], { tidal: true }), local)).toEqual(done);
    expect(nextStep(progress(["local"], { local: true }), local)).toEqual(done);
  });

  it("returns to the choice when every chosen source was skipped", () => {
    expect(nextStep(progress(["tidal", "local"]), local)).toEqual(choose);
    expect(nextStep(progress(["local"]), local)).toEqual(choose);
  });

  it("does not count a source that was not set up as done", () => {
    expect(nextStep(progress(["tidal", "local"], { tidal: false, local: false }), local)).toEqual(choose);
  });

  it("goes back one step, from Done to the last source, and from the first source to the choice", () => {
    expect(previousStep(["tidal", "local"], local)).toEqual(tidal);
    expect(previousStep(["tidal", "local"], tidal)).toEqual(choose);
    expect(previousStep(["tidal", "local"], done)).toEqual(local);
    expect(previousStep(["tidal"], done)).toEqual(tidal);
    expect(previousStep([], done)).toEqual(choose);
    expect(previousStep(["tidal"], choose)).toEqual(choose);
  });

  it("needs at least one source to continue from the choice", () => {
    expect(canContinueChoice([])).toBe(false);
    expect(canContinueChoice(["tidal"])).toBe(true);
  });
});

describe("the enable and disable changes", () => {
  it("disables the source the user did not choose", () => {
    expect(enablementChanges(["local"], { tidal: true, local: true })).toEqual([
      { source: "tidal", enabled: false },
    ]);
  });

  it("switches chosen sources on before switching the others off", () => {
    expect(enablementChanges(["local"], { tidal: true, local: false })).toEqual([
      { source: "local", enabled: true },
      { source: "tidal", enabled: false },
    ]);
  });

  it("changes nothing when the chosen set is the enabled one", () => {
    expect(enablementChanges(["tidal", "local"], { tidal: true, local: true })).toEqual([]);
  });
});
