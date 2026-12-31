import type { RemoteCastDevice, RemoteOutput } from "../lib/api";
import type { IconName } from "../lib/components/Icon.svelte";
import { chosenIcon, kindIcon } from "../lib/deviceIcons";
import type { SheetItem } from "./actions.svelte";
import { castFailure } from "./castText";
import type { Remote } from "./context";
import { t } from "./i18n.svelte";
import { RemoteError } from "./rpc";

/// The icon the PC shows an output with: the one chosen there, else the one of its kind. Null: chosen to have none.
function iconOf({ icon, kind }: RemoteOutput): IconName | null {
  return icon === "none" ? null : (chosenIcon(icon) ?? kindIcon(kind));
}

const nameOf = (output: RemoteOutput) => output.name ?? t("where.default");

/// Where the music plays (RM2-D27): the PC's outputs, and the TIDAL Connect players it knows, in one sheet. A phone
/// picks one and nothing more; how an output plays is set on the PC.
export class Places {
  /// What the PC said last. It shows while the PC looks again.
  private outputs = $state.raw<RemoteOutput[] | null>(null);
  private players = $state.raw<RemoteCastDevice[]>([]);
  private looking = $state(false);
  private browse: Promise<void> | null = null;

  /// The Connect player that has the PC's queue, or null while the PC plays.
  readonly player = $derived.by(() => this.remote.store.state?.castDevice ?? null);
  /// What the player's top says.
  readonly now = $derived.by(() => this.player ?? this.remote.store.state?.output?.name ?? t("where.default"));
  /// The PC has a player to offer, and offers them. It looks for them only once the sheet opens (TC-D8).
  private readonly offered = $derived.by(() => this.remote.store.state?.castAvailable === true);

  constructor(private readonly remote: Pick<Remote, "api" | "actions" | "store">) {}

  private get items(): SheetItem[] {
    return [...this.outputItems(), ...(this.offered ? this.playerItems() : [])];
  }

  private outputItems(): SheetItem[] {
    const group = t("where.pc");
    if (!this.outputs) return [{ group, label: t("common.loading"), icon: "speaker", disabled: true, run: () => {} }];
    return this.outputs.map((output, i) => {
      const inUse = output.selected && this.player === null;
      const facts = [output.now, output.exclusive && t("where.exclusive"), !output.connected && t("where.away")];
      return {
        group: i === 0 ? group : undefined,
        label: nameOf(output),
        icon: iconOf(output),
        detail: facts.filter(Boolean).join(" · "),
        chosen: inUse,
        run: () => (inUse ? undefined : this.pick(output)),
      };
    });
  }

  private playerItems(): SheetItem[] {
    const group = "TIDAL Connect";
    if (this.players.length === 0) {
      return this.looking ? [{ group, label: t("cast.looking"), icon: "cast", disabled: true, run: () => {} }] : [];
    }
    return this.players.map((device, i) => {
      const inUse = device.name === this.player;
      return {
        group: i === 0 ? group : undefined,
        label: device.name,
        icon: "cast",
        detail: inUse ? "" : t(this.looking ? "cast.looking" : device.found ? "cast.found" : "cast.notFound"),
        disabled: !inUse && (this.looking || !device.found),
        chosen: inUse,
        run: () => (inUse ? undefined : this.castTo(device)),
      };
    });
  }

  open() {
    const items = () => this.items;
    const sheet = {
      title: t("where.title"),
      get items() {
        return items();
      },
    };
    this.remote.actions.sheet = sheet;
    void this.read().then(() => {
      if (this.items.length === 0 && this.remote.actions.sheet === sheet) this.remote.actions.sheet = null;
    });
    if (this.offered) void this.look();
  }

  private async read() {
    try {
      this.outputs = await this.remote.api.outputs();
    } catch (e) {
      this.outputs = [];
      this.remote.actions.fail(e);
    }
  }

  /// Asks for the known players. The PC looks for them for up to 5 s; a question already out is joined.
  private look(): Promise<void> {
    this.browse ??= (async () => {
      this.looking = true;
      try {
        this.players = await this.remote.api.castDevices();
      } catch {
        // Refused: turned off since, or a PC without casting.
        this.players = [];
      } finally {
        this.looking = false;
        this.browse = null;
      }
    })();
    return this.browse;
  }

  /// Plays there from now on, and brings the music back to the PC while it casts. Before an output that would be
  /// louder than now the PC refuses once, by its own rule and setting, and the phone asks.
  private async pick(output: RemoteOutput, fullVolume = false) {
    const { api, actions } = this.remote;
    try {
      await api.setOutput(output.id, fullVolume);
      this.outputs = this.outputs?.map((one) => ({ ...one, selected: one.id === output.id })) ?? null;
    } catch (e) {
      const code = e instanceof RemoteError ? e.code : "";
      if (code === "louder") this.askFirst(output);
      else if (code === "forbidden") actions.notify(t("where.gone"));
      else if (code === "failed") actions.notify(t("where.failed", { output: nameOf(output) }));
      else actions.fail(e);
    }
  }

  private askFirst(output: RemoteOutput) {
    this.remote.actions.sheet = {
      title: t("where.louder.title"),
      text: t("where.louder.text", { output: nameOf(output) }),
      items: [{ label: t("where.louder.confirm"), icon: "volume-2", run: () => this.pick(output, true) }],
    };
  }

  async castTo(device: Pick<RemoteCastDevice, "id" | "name">) {
    const { api, actions } = this.remote;
    actions.notify(t("cast.connecting", { device: device.name }));
    try {
      await api.castTo(device.id);
    } catch (e) {
      actions.notify(castFailure(e, device.name));
    }
  }

  async stopCast() {
    try {
      await this.remote.api.stopCast();
    } catch {
      this.remote.actions.notify(t("cast.stopFailed"));
    }
  }
}
