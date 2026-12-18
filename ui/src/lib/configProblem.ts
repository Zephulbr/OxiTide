import { api, type ConfigProblem } from "./api";
import { t } from "./i18n.svelte";
import type { Toasts } from "./toasts.svelte";

/// The startup notice for a config.toml that could not be read (issue #24):
/// the app runs on defaults, so say so instead of resetting silently. The
/// parser's reason is English, like other driver and library details.
export function configProblemMessage(problem: ConfigProblem): string {
  const detail =
    problem.line !== null
      ? t("configProblem.atLine", { line: problem.line, reason: problem.message })
      : problem.message;
  return problem.backup
    ? t("configProblem.kept", { file: problem.backup, detail })
    : t("configProblem.notKept", { detail });
}

/// Shows the notice once per page load when startup set the file aside.
export async function showConfigProblem(toasts: Toasts): Promise<void> {
  let problem: ConfigProblem | null;
  try {
    problem = await api.getConfigProblem();
  } catch {
    return;
  }
  if (!problem) return;
  toasts.show(configProblemMessage(problem), {
    severity: "error",
    action: {
      label: t("configProblem.openFolder"),
      run: () => void api.openConfigFolder().catch(() => {}),
    },
  });
}
