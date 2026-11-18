import type { NoticeId } from "./notices";

/// The notices the user has dismissed this session. It lives outside the notice area so
/// a remount (mini mode, a restart of the view) does not bring a dismissed notice back.
export function createNoticeDismissals() {
  let ids = $state<NoticeId[]>([]);
  return {
    get ids(): ReadonlySet<NoticeId> {
      return new Set(ids);
    },
    dismiss(id: NoticeId) {
      if (!ids.includes(id)) ids = [...ids, id];
    },
  };
}

export const noticeDismissals = createNoticeDismissals();
