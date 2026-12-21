// What the "Welcome to OxiTide 2.0" screen shows (DESIGN §2.21): its features in tour order, and
// the sleeves that wait for their own page.
import type { IconName } from "../components/Icon.svelte";
import type { MessageKey } from "../i18n.svelte";
import type { Cue } from "./cues";
import type { Arrival } from "./wire";

/// The major version this screen greets. A later major without a screen of its own keeps the
/// What's new sheet's greeting (`updates.svelte.ts`).
export const WELCOME_MAJOR = 2;

export type FeatureId = "music" | "sidebar" | "connect" | "playlists";
export type SleeveArt = FeatureId | "blank";

export interface Feature {
  id: FeatureId;
  name: MessageKey;
  /// One line under the stack, while its sleeve is in front.
  text: MessageKey;
  steps: readonly MessageKey[];
  /// The step the page opens on.
  start: number;
  /// The button that goes to the real place in the app.
  tryIt: MessageKey;
  icon: IconName;
  /// The screen's accent while the feature is in front (the cover colour's part).
  tint: string;
}

export const FEATURES: readonly Feature[] = [
  {
    id: "music",
    name: "welcome.music.name",
    text: "welcome.music.text",
    steps: ["welcome.music.step1", "welcome.music.step2", "welcome.music.step3"],
    start: 0,
    tryIt: "welcome.music.try",
    icon: "folder-plus",
    tint: "#eaa552",
  },
  {
    id: "sidebar",
    name: "welcome.sidebar.name",
    text: "welcome.sidebar.text",
    steps: ["welcome.sidebar.step1", "welcome.sidebar.step2", "welcome.sidebar.step3", "welcome.sidebar.step4"],
    start: 0,
    tryIt: "welcome.sidebar.try",
    icon: "pencil",
    tint: "#f3a68c",
  },
  {
    id: "connect",
    name: "welcome.connect.name",
    text: "welcome.connect.text",
    steps: ["welcome.connect.step1", "welcome.connect.step2", "welcome.connect.step3", "welcome.connect.step4"],
    // The output menu is already open (owner, 2026-12-21); the step above says how to open it.
    start: 1,
    tryIt: "welcome.connect.try",
    icon: "cast",
    tint: "#7fd6e6",
  },
  {
    id: "playlists",
    name: "welcome.playlists.name",
    text: "welcome.playlists.text",
    steps: ["welcome.playlists.step1", "welcome.playlists.step2", "welcome.playlists.step3"],
    start: 0,
    tryIt: "welcome.playlists.try",
    icon: "plus",
    tint: "#e8a869",
  },
];

/// Sleeves at the back of the stack whose pages are still to come. Before 2.0 ships each becomes a
/// feature above, with its art (owner, 2026-12-21).
export const WAITING: readonly MessageKey[] = ["welcome.tagEditor.name", "welcome.mixes.name"];

/// What a sketch points the line at. `el` is read again whenever the window changes size.
export interface Target {
  el: () => Element | null | undefined;
  arrival?: Arrival;
  /// The ring's corner radius.
  radius?: number;
}

/// What every sketch takes: the step to act out, and how it answers.
export interface SketchProps {
  cue: Cue;
  /// The user did a step in the sketch itself: light its line, without acting it out again.
  onstep: (step: number) => void;
  /// Draw the line to a part, or take it away.
  onpoint: (target: Target | null) => void;
}
