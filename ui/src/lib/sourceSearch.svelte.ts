import type { SearchHits } from "./api";

/// The most a source returns for one query (the `search_source` limit).
export const SOURCE_SEARCH_LIMIT = 50;

const MIN_LIVE_CHARS = 2;

export interface SourceAnswer {
  /// The query this answer is for.
  readonly query: string;
  readonly status: "loading" | "ready" | "failed";
  /// The hits the source gave. Kept while a newer query loads, as the TIDAL
  /// search keeps its results on screen until the next ones land.
  readonly hits: SearchHits | null;
  /// The failure's message; "" unless `status` is "failed".
  readonly error: string;
}

export interface SourceSearchDeps {
  /// One source's search for `query`, through the page cache.
  fetch(source: string, query: string): Promise<SearchHits>;
  /// A cached answer for `query` that may be shown, with no request.
  peek(source: string, query: string): SearchHits | undefined;
  /// The sources a query asks when it runs: enabled, searchable and able to
  /// answer at that moment.
  sources(): readonly string[];
}

export interface SourceSearch {
  /// The typed text.
  readonly query: string;
  /// The query last asked, trimmed; "" when none.
  readonly answered: string;
  answer(source: string): SourceAnswer | undefined;
  /// Debounced like `createSearch`; under two characters it clears.
  setQuery(text: string): void;
  /// Enter: asks now.
  runNow(): void;
  /// Asks one source the answered query again, whatever it answered before.
  retry(source: string): void;
  /// Asks one source the answered query when it has no answer, or a failed one:
  /// a source that has just become able to answer.
  refresh(source: string): void;
  /// Back to a query: cached answers show at once and the rest are asked.
  restore(text: string): void;
  reset(): void;
  /// The page is leaving: a pending run and any answer in flight are dropped.
  dispose(): void;
}

/// Latest-wins answers, one per source, for one typed query. Each source
/// settles on its own: a slow or failing source never holds up the others, and
/// a source's answer for an earlier query never lands.
export function createSourceSearch(deps: SourceSearchDeps, delayMs = 300): SourceSearch {
  let query = $state("");
  let answered = $state("");
  let answers = $state.raw<Record<string, SourceAnswer>>({});
  let timer: ReturnType<typeof setTimeout> | null = null;
  /// Bumped by every new query, so answers for an earlier one are dropped.
  let epoch = 0;
  /// The latest request per source: a retry supersedes its earlier request.
  const attempts = new Map<string, number>();

  function cancel() {
    if (timer !== null) {
      clearTimeout(timer);
      timer = null;
    }
  }

  function ask(source: string, text: string, previous: SourceAnswer | undefined) {
    const attempt = (attempts.get(source) ?? 0) + 1;
    attempts.set(source, attempt);
    const started = epoch;
    const current = () => epoch === started && attempts.get(source) === attempt;
    answers = {
      ...answers,
      [source]: { query: text, status: "loading", hits: previous?.hits ?? null, error: "" },
    };
    new Promise<SearchHits>((resolve) => resolve(deps.fetch(source, text))).then(
      (hits) => {
        if (current()) answers = { ...answers, [source]: { query: text, status: "ready", hits, error: "" } };
      },
      (error: unknown) => {
        if (current()) {
          answers = { ...answers, [source]: { query: text, status: "failed", hits: null, error: String(error) } };
        }
      },
    );
  }

  function runAll(text: string) {
    cancel();
    epoch += 1;
    answered = text;
    const before = answers;
    answers = {};
    for (const source of deps.sources()) ask(source, text, before[source]);
  }

  function clear() {
    cancel();
    epoch += 1;
    answered = "";
    answers = {};
  }

  return {
    get query() {
      return query;
    },
    get answered() {
      return answered;
    },
    answer(source) {
      return answers[source];
    },
    setQuery(text) {
      query = text;
      if (text.trim().length < MIN_LIVE_CHARS) {
        clear();
        return;
      }
      cancel();
      // Answers in flight for the text the user has moved past never land.
      epoch += 1;
      timer = setTimeout(() => {
        timer = null;
        runAll(query.trim());
      }, delayMs);
    },
    runNow() {
      if (query.trim().length === 0) {
        clear();
        return;
      }
      runAll(query.trim());
    },
    retry(source) {
      if (answered !== "") ask(source, answered, answers[source]);
    },
    refresh(source) {
      const current = answers[source];
      if (answered !== "" && (current === undefined || current.status === "failed")) {
        ask(source, answered, current);
      }
    },
    restore(text) {
      const trimmed = text.trim();
      cancel();
      epoch += 1;
      query = text;
      answered = trimmed;
      const sources = deps.sources();
      const next: Record<string, SourceAnswer> = {};
      for (const source of sources) {
        const cached = deps.peek(source, trimmed);
        if (cached !== undefined) next[source] = { query: trimmed, status: "ready", hits: cached, error: "" };
      }
      answers = next;
      for (const source of sources) {
        if (next[source] === undefined) ask(source, trimmed, undefined);
      }
    },
    reset() {
      query = "";
      clear();
    },
    dispose() {
      query = "";
      clear();
    },
  };
}
