/// The first-run setup (V2-D37): choose the sources, one step per chosen source, then
/// Done. Pure, so the step rules are tested without the screen.

/// The shipped sources, in the order their steps come.
export type SetupSource = "tidal" | "local";
export const SETUP_SOURCES: readonly SetupSource[] = ["tidal", "local"];

export type SetupStep = { kind: "choose" } | { kind: "source"; source: SetupSource } | { kind: "done" };

/// `chosen`: the sources the user kept on. `done`: the sources set up (signed in, or
/// with a folder started); a skipped source is neither.
export interface SetupProgress {
  chosen: readonly SetupSource[];
  done: Readonly<Partial<Record<SetupSource, boolean>>>;
}

export function stepOrder(chosen: readonly SetupSource[]): SetupSource[] {
  return SETUP_SOURCES.filter((source) => chosen.includes(source));
}

/// The step after Choose: the first chosen source, or Choose again when none is chosen.
export function firstStep(chosen: readonly SetupSource[]): SetupStep {
  const [first] = stepOrder(chosen);
  return first === undefined ? { kind: "choose" } : { kind: "source", source: first };
}

/// Continue or skip from `current`. After the last source it is Done when some source
/// was set up, and back to the choice when every chosen source was skipped.
export function nextStep(progress: SetupProgress, current: SetupStep): SetupStep {
  if (current.kind === "choose") return firstStep(progress.chosen);
  if (current.kind === "done") return current;
  const order = stepOrder(progress.chosen);
  const after = order[order.indexOf(current.source) + 1];
  if (after !== undefined) return { kind: "source", source: after };
  const someDone = order.some((source) => progress.done[source] === true);
  return someDone ? { kind: "done" } : { kind: "choose" };
}

/// Back from `current`: the previous source, Choose from the first, and the last source from Done.
export function previousStep(chosen: readonly SetupSource[], current: SetupStep): SetupStep {
  const order = stepOrder(chosen);
  if (current.kind === "choose") return current;
  if (current.kind === "done") {
    const last = order[order.length - 1];
    return last === undefined ? { kind: "choose" } : { kind: "source", source: last };
  }
  const index = order.indexOf(current.source);
  return index > 0 ? { kind: "source", source: order[index - 1] } : { kind: "choose" };
}

/// Continue on the choice screen needs at least one source.
export function canContinueChoice(chosen: readonly SetupSource[]): boolean {
  return chosen.length > 0;
}

/// The enable/disable changes that make the chosen set the enabled one. Chosen sources
/// are switched on first, so the last enabled source is never switched off.
export function enablementChanges(
  chosen: readonly SetupSource[],
  enabled: Readonly<Record<SetupSource, boolean>>,
): { source: SetupSource; enabled: boolean }[] {
  const on = SETUP_SOURCES.filter((source) => chosen.includes(source) && !enabled[source]).map((source) => ({
    source,
    enabled: true,
  }));
  const off = SETUP_SOURCES.filter((source) => !chosen.includes(source) && enabled[source]).map((source) => ({
    source,
    enabled: false,
  }));
  return [...on, ...off];
}
