import { nothingLeftToAnalyse } from "./analysisStatus.svelte";
import type { AnalysisStatus, LocalMixShelf, LocalSoundMixes } from "./api";

/// What stands where Local's mixes by sound go on the Mixes page: the mixes, or why there is
/// none yet.
export type SoundMixState =
  | { kind: "mixes"; shelves: LocalMixShelf[] }
  /// The library is still being analysed: `analysed` of `needed`.
  | { kind: "analysing"; analysed: number; needed: number }
  /// The library as it is cannot make one: nothing is left to analyse and `analysed` is under
  /// `needed`.
  | { kind: "unreachable"; analysed: number; needed: number }
  /// *Analyse library*, which they need, is off.
  | { kind: "off" };

/// `needed` is the backend's number; a library that has reached it and still has no sound mix
/// says nothing (`null`), since neither more analysis nor the setting would be the reason. The
/// line that counts up stands only while the count can still move: with nothing left to analyse
/// it says what the mixes need instead. The status counts what `analysed` counts (this
/// version's analyses) and is the newer of the two reads. `analysisOn` is `null` while the
/// setting is not known, `analysis` until it has been read.
export function soundMixState(
  sound: LocalSoundMixes | null,
  analysisOn: boolean | null,
  analysis: AnalysisStatus | null,
): SoundMixState | null {
  if (sound === null) return null;
  if (sound.shelves.length > 0) return { kind: "mixes", shelves: sound.shelves };
  if (sound.analysed >= sound.needed || analysisOn === null) return null;
  if (!analysisOn) return { kind: "off" };
  if (analysis !== null && nothingLeftToAnalyse(analysis) && analysis.analysed < sound.needed) {
    return { kind: "unreachable", analysed: analysis.analysed, needed: sound.needed };
  }
  return { kind: "analysing", analysed: sound.analysed, needed: sound.needed };
}
