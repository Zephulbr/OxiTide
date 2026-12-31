import type { SourceInfo } from "../lib/api";
import type { RemoteApi } from "./api";
import { localBrowsable, tidalBrowsable } from "./sources";

/// Where music comes from: TIDAL, or the files on the PC.
export type Source = "tidal" | "local";

/// The PC's sources as every page sees them. The shell asks; the pages only read.
export class Sources {
  list = $state.raw<readonly SourceInfo[] | null>(null);
  /// The PC was asked and answered, or could not: what shows from here on is as good as it gets.
  asked = $state(false);

  readonly tidal = $derived(tidalBrowsable(this.list));
  readonly local = $derived(localBrowsable(this.list));
  readonly both = $derived(this.tidal && this.local);

  constructor(private readonly api: Pick<RemoteApi, "getSources">) {}

  /// The PC's answer now, or null without one. A failed question changes nothing.
  async ask(): Promise<readonly SourceInfo[] | null> {
    try {
      this.list = await this.api.getSources();
      return this.list;
    } catch {
      return null;
    } finally {
      this.asked = true;
    }
  }

  /// `wanted`, or the only one there is.
  pick(wanted: Source): Source {
    if (this.both) return wanted;
    return this.local ? "local" : "tidal";
  }
}
