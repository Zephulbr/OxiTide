import type { LocalMixKind, LocalMixOrder } from "./api";

/// The order a mix page was last given, per mix id, for this run of the app (M6 T48). Not a
/// setting: nothing is saved.
const chosen = new Map<string, LocalMixOrder>();

export const mixOrderFor = (id: string): LocalMixOrder => chosen.get(id) ?? "mix";

export function rememberMixOrder(id: string, order: LocalMixOrder) {
  chosen.set(id, order);
}

export const forgetMixOrders = () => chosen.clear();

/// Whether a mix has two orders to offer: the sound mixes are made in flow order already, so
/// the PC pages both the same.
export const hasMixOrders = (kind: LocalMixKind) => kind !== "similar" && kind !== "flow";
