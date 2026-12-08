/// The recent searches a search field is offering, for a page that lists them
/// itself instead of the field's dropdown (Explore's pocket beside the scope
/// lip). The field keeps `open`, `items` and `active` current and sets the
/// three answers; the page reads the first and calls the others, so the field
/// keeps its keyboard handling and its combobox wiring (`search-suggestions`,
/// `search-suggestion-<i>`, which the page's list must carry).
export class RecentOffer {
  /// The field has focus (and Esc has not closed the list): open even while
  /// nothing matches what is typed, so the page's list stays steady.
  open = $state(false);
  /// Every recent search, the ones matching what is typed first.
  items = $state<readonly string[]>([]);
  /// The one the arrow keys (or the pointer) are on; -1 for none.
  active = $state(-1);
  /// Searches for a recent search, as Enter on it does.
  pick: (query: string) => void = () => {};
  /// Forgets every recent search.
  clear: () => void = () => {};
  /// Marks one as the active one (-1 for none).
  hover: (index: number) => void = () => {};
}
