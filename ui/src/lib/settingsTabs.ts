/// Sources is the first tab (V2-D38), and Settings opens on the first tab.
export const SETTINGS_TABS = [
  "sources",
  "appearance",
  "playback",
  "content",
  "connections",
  "storage",
  "system",
] as const;

export type SettingsTab = (typeof SETTINGS_TABS)[number];

export function nextTab(current: SettingsTab, direction: 1 | -1): SettingsTab {
  const index = SETTINGS_TABS.indexOf(current);
  return SETTINGS_TABS[(index + direction + SETTINGS_TABS.length) % SETTINGS_TABS.length];
}
