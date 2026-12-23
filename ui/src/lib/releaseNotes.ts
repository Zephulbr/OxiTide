// Release notes in the app (update flow spec `2026-12-18-oxitide-update-flow-design.md`).
// Entries come from the updater manifest (`UpdateInfo.changelog`) before an
// update and from the bundle (`virtual:release-notes`) after one. Item text is
// a small inline Markdown subset, turned into tokens here and rendered by
// Svelte as text: no HTML from the notes ever reaches the page.
import bundled from "virtual:release-notes";
import type { ReleaseEntry, ReleaseSectionKind } from "./api";
import type { MessageKey } from "./i18n.svelte";

const REPO = "https://github.com/Zephulbr/OxiTide";

export const SECTION_LABEL: Record<ReleaseSectionKind, MessageKey> = {
  new: "notes.section.new",
  improvements: "notes.section.improvements",
  fixes: "notes.section.fixes",
};

export function issueUrl(issue: number): string {
  return `${REPO}/issues/${issue}`;
}

export function releaseUrl(version: string): string {
  return `${REPO}/releases/tag/v${version}`;
}

export const RELEASES_URL = `${REPO}/releases`;

function parseVersion(text: string): { core: number[]; pre: string | null } | null {
  const m = /^(\d+)\.(\d+)\.(\d+)(?:-([0-9A-Za-z.]+))?$/.exec(text);
  if (!m) return null;
  return { core: [Number(m[1]), Number(m[2]), Number(m[3])], pre: m[4] ?? null };
}

/// "2.0.0" → "2.0", as a greeting says it.
export function shortVersion(version: string): string {
  return version.split(".").slice(0, 2).join(".");
}

/// The major of `X.Y.Z`, or null for text that is not a version.
export function majorOf(version: string): number | null {
  return parseVersion(version)?.core[0] ?? null;
}

/// Negative when `a` is older; a prerelease sorts before its release. Text
/// that is not a version sorts as equal (it is never shown as newer).
export function compareVersions(a: string, b: string): number {
  const x = parseVersion(a);
  const y = parseVersion(b);
  if (!x || !y) return 0;
  for (let i = 0; i < 3; i += 1) {
    if (x.core[i] !== y.core[i]) return x.core[i] - y.core[i];
  }
  if (x.pre === y.pre) return 0;
  if (x.pre === null) return 1;
  if (y.pre === null) return -1;
  const [p, q] = [Number(x.pre), Number(y.pre)];
  if (Number.isInteger(p) && Number.isInteger(q)) return p - q;
  return x.pre < y.pre ? -1 : 1;
}

/// Bundled entries newer than `since` up to `current`, newest first; with no
/// `since`, just `current` (an update from a build that kept no record).
export function notesSince(
  since: string | null,
  current: string,
  entries: ReleaseEntry[] = bundled,
): ReleaseEntry[] {
  return entries
    .filter((e) => compareVersions(e.version, current) <= 0)
    .filter((e) => (since === null ? e.version === current : compareVersions(e.version, since) > 0))
    .sort((a, b) => compareVersions(b.version, a.version));
}

/// Every bundled entry up to `current`, newest first (Settings → Release notes).
export function historyUpTo(current: string, entries: ReleaseEntry[] = bundled): ReleaseEntry[] {
  return entries
    .filter((e) => compareVersions(e.version, current) <= 0)
    .sort((a, b) => compareVersions(b.version, a.version));
}

export type InlineToken =
  | { kind: "text"; text: string }
  | { kind: "bold"; text: string }
  | { kind: "code"; text: string }
  | { kind: "link"; text: string; href: string };

const INLINE = /\*\*(.+?)\*\*|`([^`]+)`|\[([^\]]+)\]\(([^)\s]+)\)/g;

/// Strip the subset's markers (a link inside bold keeps only its text).
function plain(text: string): string {
  return text.replace(/`([^`]+)`/g, "$1").replace(/\[([^\]]+)\]\([^)\s]+\)/g, "$1");
}

/// Item text as tokens. Only `https:` links become links; anything else keeps
/// its text.
export function inlineTokens(text: string): InlineToken[] {
  const tokens: InlineToken[] = [];
  let last = 0;
  for (const m of text.matchAll(INLINE)) {
    const at = m.index ?? 0;
    if (at > last) tokens.push({ kind: "text", text: text.slice(last, at) });
    const [, bold, code, label, href] = m;
    if (bold !== undefined) tokens.push({ kind: "bold", text: plain(bold) });
    else if (code !== undefined) tokens.push({ kind: "code", text: code });
    else if (/^https:\/\//.test(href)) tokens.push({ kind: "link", text: label, href });
    else tokens.push({ kind: "text", text: label });
    last = at + m[0].length;
  }
  if (last < text.length) tokens.push({ kind: "text", text: text.slice(last) });
  return tokens;
}
