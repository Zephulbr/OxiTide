// Release notes for the app and the updater manifest (spec
// `2026-12-18-oxitide-update-flow-design.md`, UF-D2–D6).
//
// `docs/release-notes/vX.Y.Z.md` is the single source. The app shows a summary,
// an optional "Before you update" warning and three kinds of section (New,
// Improvements, Fixes); the disclaimer, Install and Known limits stay on
// GitHub. Items keep a small inline Markdown subset (bold, code, links); an
// issue reference in parentheses after a phrase becomes a number in `issues`.
//
// Used by `make-manifest.mjs` (release time) and the UI's Vite plugin (build
// time), so the app and the manifest always agree. Rust never parses Markdown.
import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";

/// Section kinds, in the order the app shows them.
export const KINDS = ["new", "improvements", "fixes"];

/// Plain-text labels for `plainText` (pre-1.2 installs show that text as is).
const KIND_LABELS = { new: "New", improvements: "Improvements", fixes: "Fixes" };

/// How many releases `latest.json` carries (UF-D5).
export const CHANGELOG_LIMIT = 15;

/// From this version on, a notes file may only use the headings below.
export const STRICT_FROM = "1.2.0";
const ALLOWED_HEADINGS = /^(New|Improvements|Fixes|Before you update|Install|Known limits.*)$/;

/// Headings the app never shows: install steps, limits, the 1.0 perf report.
const DROPPED = /^(install|known limits|linux|performance)\b/i;
const BEFORE = /^before you update$/i;

/// The kind a heading maps to, or null for a dropped one (UF-D3).
export function sectionKind(heading) {
  const h = heading.trim();
  if (DROPPED.test(h)) return null;
  if (/^fix/i.test(h)) return "fixes";
  if (/^(improvement|change)/i.test(h)) return "improvements";
  return "new";
}

/// "1.2.0" / "2.0.0-3" -> comparable parts; null when it is not a version.
function parseVersion(text) {
  const m = /^(\d+)\.(\d+)\.(\d+)(?:-([0-9A-Za-z.]+))?$/.exec(text);
  if (!m) return null;
  return { core: [Number(m[1]), Number(m[2]), Number(m[3])], pre: m[4] ?? null };
}

export function isPrerelease(version) {
  return parseVersion(version)?.pre != null;
}

/// Negative when `a` is older than `b`. A prerelease sorts before its release.
export function compareVersions(a, b) {
  const x = parseVersion(a);
  const y = parseVersion(b);
  if (!x || !y) throw new Error(`not a version: ${!x ? a : b}`);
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

const ISSUE_LINK = /\[#(\d+)\]\(https:\/\/github\.com\/[^)\s]+\/issues\/\d+\)/g;
/// " ([#7](…))" or " ([#7](…), [#8](…))" right after a phrase.
const ISSUE_GROUP = /\s*\((\[#\d+\]\(https:\/\/github\.com\/[^)\s]+\/issues\/\d+\)(?:,\s*\[#\d+\]\(https:\/\/github\.com\/[^)\s]+\/issues\/\d+\))*)\)/g;

/// One item: its inline text, with parenthesised issue references moved out.
export function toItem(text) {
  const issues = [];
  const stripped = text.replace(ISSUE_GROUP, (_, group) => {
    for (const m of group.matchAll(ISSUE_LINK)) issues.push(Number(m[1]));
    return "";
  });
  return { text: stripped.trim(), issues };
}

/// Parse one notes file into an entry the app and the manifest carry.
export function parseNotes(markdown, version) {
  const lines = markdown.replace(/\r\n?/g, "\n").split("\n");
  const summary = [];
  const before = [];
  /** @type {Map<string, {text: string, issues: number[]}[]>} */
  const byKind = new Map(KINDS.map((kind) => [kind, []]));

  // Where blocks go: "summary" before the first heading, then a kind, the
  // Before you update list, or nowhere (a dropped section).
  let target = "summary";
  let parentDropped = false;
  let block = null; // the paragraph or list item being collected

  const flush = () => {
    if (block === null) return;
    const text = block.join(" ").replace(/\s+/g, " ").trim();
    block = null;
    if (!text) return;
    if (target === "summary") summary.push(text);
    else if (target === "before") before.push(text);
    else if (target) byKind.get(target).push(toItem(text));
  };

  for (const raw of lines) {
    const line = raw.trimEnd();
    const heading = /^(#{2,3})\s+(.+)$/.exec(line);
    if (heading) {
      flush();
      const [, hashes, title] = heading;
      if (hashes === "##") {
        if (BEFORE.test(title.trim())) {
          target = "before";
          parentDropped = false;
        } else {
          target = sectionKind(title);
          parentDropped = target === null;
        }
      } else {
        // A sub-heading starts a section of its own kind, unless its parent
        // is one the app drops.
        target = parentDropped ? null : sectionKind(title);
      }
      continue;
    }
    if (line.trim() === "") {
      flush();
      continue;
    }
    // The disclaimer (and any quote) and tables stay on GitHub.
    if (/^\s*>/.test(line) || /^\s*\|/.test(line)) {
      flush();
      continue;
    }
    const listItem = /^\s*[-*]\s+(.*)$/.exec(line);
    if (listItem) {
      flush();
      block = [listItem[1]];
      continue;
    }
    if (block === null) block = [];
    block.push(line.trim());
  }
  flush();

  return {
    version,
    summary: summary.join(" "),
    before,
    sections: KINDS.filter((kind) => byKind.get(kind).length > 0).map((kind) => ({
      kind,
      items: byKind.get(kind),
    })),
  };
}

/// Headings a notes file may not use (empty when it is fine). Files older
/// than `STRICT_FROM` are what was published and are never checked.
export function headingProblems(markdown, version) {
  if (compareVersions(version, STRICT_FROM) < 0) return [];
  const problems = [];
  for (const line of markdown.replace(/\r\n?/g, "\n").split("\n")) {
    const m = /^(#{2,6})\s+(.+?)\s*$/.exec(line);
    if (!m) continue;
    if (m[1] !== "##") problems.push(`v${version}: sub-heading "${m[2]}" (use bold leads instead)`);
    else if (!ALLOWED_HEADINGS.test(m[2])) {
      problems.push(`v${version}: heading "${m[2]}" (use New, Improvements, Fixes or Before you update)`);
    }
  }
  return problems;
}

function stripInline(text) {
  return text
    .replace(/\*\*(.+?)\*\*/g, "$1")
    .replace(/`([^`]+)`/g, "$1")
    .replace(/\[([^\]]+)\]\([^)]+\)/g, "$1");
}

/// The entry as plain text, for `latest.json`'s `notes`: installs before 1.2
/// show that field as is in their Settings row.
export function plainText(entry) {
  const parts = [stripInline(entry.summary)];
  if (entry.before.length > 0) {
    parts.push(`Before you update: ${entry.before.map(stripInline).join(" ")}`);
  }
  for (const section of entry.sections) {
    const items = section.items.map((item) => {
      const refs = item.issues.map((n) => `#${n}`).join(", ");
      return `- ${stripInline(item.text)}${refs ? ` (${refs})` : ""}`;
    });
    parts.push([KIND_LABELS[section.kind], ...items].join("\n"));
  }
  return parts.join("\n\n");
}

/// Entries up to `upTo`, newest first, at most `limit`. Prereleases are left
/// out unless `upTo` is that prerelease (a 2.0 prerelease build shows its own).
export function selectEntries(entries, upTo, limit = Infinity) {
  return entries
    .filter((e) => compareVersions(e.version, upTo) <= 0)
    .filter((e) => !isPrerelease(e.version) || e.version === upTo)
    .sort((a, b) => compareVersions(b.version, a.version))
    .slice(0, limit);
}

/// Every `vX.Y.Z.md` in `dir`, as `{ version, markdown }`.
export function readNotesDir(dir) {
  return readdirSync(dir)
    .map((name) => /^v(\d+\.\d+\.\d+(?:-[0-9A-Za-z.]+)?)\.md$/.exec(name))
    .filter(Boolean)
    .map(([name, version]) => ({ version, markdown: readFileSync(join(dir, name), "utf8") }));
}

/// The parsed entries of `dir` up to `upTo`, newest first.
export function loadEntries(dir, upTo, limit = Infinity) {
  return selectEntries(
    readNotesDir(dir).map(({ version, markdown }) => parseNotes(markdown, version)),
    upTo,
    limit,
  );
}
