/// One-shot requests to a part of the shell, from something that is not its parent (the Welcome
/// screen's "try it" buttons): the part takes the request once it can act on it. The same idea as
/// `settingsJump`, for controls that keep their own state.
function createRequest() {
  let pending = $state(false);
  return {
    get pending(): boolean {
      return pending;
    },
    ask() {
      pending = true;
    },
    /// True once per `ask`.
    take(): boolean {
      const asked = pending;
      pending = false;
      return asked;
    },
  };
}

/// The sidebar starts Arrange sidebar (`Sidebar.svelte`). It waits while the sidebar is a rail,
/// which has no arrange mode.
export const arrangeRequest = createRequest();

/// The player bar opens the menu behind its quality badge (`PlayerBar.svelte`). It waits while no
/// track is loaded: the bar has no badge then.
export const outputMenuRequest = createRequest();
