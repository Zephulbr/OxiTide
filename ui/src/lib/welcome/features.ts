// What the "Welcome to OxiTide 2.0" screen shows (DESIGN §2.21): its features in tour order, and
// the sleeves that wait for their own page.
import type { IconName } from "../components/Icon.svelte";
import type { MessageKey } from "../i18n.svelte";
import type { Cue } from "./cues";
import type { Arrival } from "./wire";

/// The major version this screen greets. A later major without a screen of its own keeps the
/// What's new sheet's greeting (`updates.svelte.ts`).
export const WELCOME_MAJOR = 2;

export type FeatureId = "music" | "sidebar" | "connect" | "playlists" | "mixes";
export type SleeveArt = FeatureId | "blank";

export interface Feature {
  id: FeatureId;
  name: MessageKey;
  /// Under the name below the stack, while its sleeve is in front.
  text: MessageKey;
  steps: readonly MessageKey[];
  /// The button that goes to the real place in the app.
  tryIt: MessageKey;
  /// Said in that button's place where the shell has no such part (Hi-Fi Rack).
  elsewhere?: MessageKey;
  icon: IconName;
  /// The screen's accent while the feature is in front (the cover colour's part).
  tint: string;
  /// How much of its sleeve's light the room takes: 1 is all of it. Set so that `--text-muted` keeps
  /// 4.5:1 everywhere on the page.
  room: number;
}

export const FEATURES: readonly Feature[] = [
  {
    id: "music",
    name: "welcome.music.name",
    text: "welcome.music.text",
    steps: ["welcome.music.step1", "welcome.music.step2", "welcome.music.step3"],
    tryIt: "welcome.music.try",
    icon: "folder-plus",
    tint: "#eaa552",
    room: 0.37,
  },
  {
    id: "sidebar",
    name: "welcome.sidebar.name",
    text: "welcome.sidebar.text",
    steps: ["welcome.sidebar.step1", "welcome.sidebar.step2", "welcome.sidebar.step3", "welcome.sidebar.step4"],
    tryIt: "welcome.sidebar.try",
    elsewhere: "welcome.sidebar.rack",
    icon: "pencil",
    tint: "#f3a68c",
    room: 0.7,
  },
  {
    id: "connect",
    name: "welcome.connect.name",
    text: "welcome.connect.text",
    steps: ["welcome.connect.step1", "welcome.connect.step2", "welcome.connect.step3", "welcome.connect.step4"],
    tryIt: "welcome.connect.try",
    // Rack casts too: its devices are listed with the outputs, in Settings.
    elsewhere: "welcome.connect.rack",
    icon: "cast",
    tint: "#7fd6e6",
    room: 0.8,
  },
  {
    id: "playlists",
    name: "welcome.playlists.name",
    text: "welcome.playlists.text",
    steps: ["welcome.playlists.step1", "welcome.playlists.step2", "welcome.playlists.step3"],
    tryIt: "welcome.playlists.try",
    icon: "plus",
    tint: "#e8a869",
    room: 0.38,
  },
  {
    id: "mixes",
    name: "welcome.mixes.name",
    text: "welcome.mixes.text",
    steps: ["welcome.mixes.step1", "welcome.mixes.step2", "welcome.mixes.step3"],
    tryIt: "welcome.mixes.try",
    icon: "cassette-tape",
    tint: "#9fd8a6",
    room: 0.46,
  },
];

/// Sleeves at the back of the stack whose pages are still to come: the Tag editor's, until the owner
/// says it is ready (2026-12-23). Before 2.0 ships it becomes a feature above, with its art.
export const WAITING: readonly MessageKey[] = ["welcome.tagEditor.name"];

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
  /// The step has been acted out to its end.
  onacted: () => void;
}
