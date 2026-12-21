<script lang="ts">
  import { onDestroy, tick, untrack } from "svelte";
  import type { SourceActivity } from "../api";
  import { appearance } from "../appearance.svelte";
  import { isWindows } from "../connectSection";
  import { t, type MessageKey } from "../i18n.svelte";
  import Icon from "../components/Icon.svelte";
  import SourceStateChip from "../components/SourceStateChip.svelte";
  import { createCues } from "./cues";
  import type { SketchProps, Target } from "./features";

  /// Local's card on Settings → Sources, for "Your own music": its state and its folders.
  let { cue, onstep, onpoint, onacted }: SketchProps = $props();

  const FOLDERS: readonly { name: MessageKey; path: string; usb: boolean }[] = isWindows()
    ? [
        { name: "welcome.sample.folder1", path: "D:\\Music", usb: false },
        { name: "welcome.sample.folder2", path: "E:\\Albums", usb: true },
      ]
    : [
        { name: "welcome.sample.folder1", path: "~/Music", usb: false },
        { name: "welcome.sample.folder2", path: "/media/usb/Albums", usb: true },
      ];
  const FILES = 1200;

  let root = $state<HTMLElement | null>(null);
  let count = $state(1);
  let read = $state<number | null>(null);
  let away = $state(false);

  const activity = $derived<SourceActivity>(
    read === null ? { kind: "none" } : { kind: "scanning", done: read, total: FILES },
  );

  const cues = createCues(() => appearance.reducedMotion);
  onDestroy(cues.clear);

  const part = (name: string, options: Omit<Target, "el"> = {}): Target => ({
    el: () => root?.querySelector(`[data-part=${name}]`),
    ...options,
  });

  async function show(target: Target) {
    await tick();
    onpoint(target);
  }

  function scan() {
    read = (read ?? 0) + FILES * 0.03;
    if (read >= FILES) {
      read = null;
      void show(part("state", { radius: 20 }));
      return;
    }
    cues.after(70, scan);
  }

  const ACTS: readonly ((act: boolean) => void)[] = [
    (act) => {
      read = null;
      away = false;
      if (act) {
        count = 1;
        cues.after(750, () => {
          count = 2;
          void show(part("add"));
        });
      }
      void show(part("add"));
    },
    () => {
      count = 2;
      away = false;
      read = 0;
      void show(part("state", { radius: 20 }));
      cues.after(200, scan);
    },
    () => {
      count = 2;
      read = null;
      away = false;
      void show(part("usb"));
      cues.after(650, () => (away = true));
    },
  ];

  $effect(() => {
    const { step, act } = cue;
    untrack(() => {
      cues.clear();
      const run = ACTS[step];
      if (!run) return;
      run(act);
      if (act) cues.whenDone(onacted);
    });
  });

  function addFolder() {
    if (count >= FOLDERS.length) return;
    cues.clear();
    count += 1;
    onstep(0);
  }
</script>

<div class="card" bind:this={root} role="group" aria-label={t("welcome.practice")}>
  <header>
    <span class="chip" aria-hidden="true"><Icon name="hard-drive" size={16} /></span>
    <strong>{t("source.local")}</strong>
    <span class="state" data-part="state"><SourceStateChip state="ready" {activity} /></span>
  </header>
  <h4>{t("sources.local.group.library")}</h4>
  <ul>
    {#each FOLDERS.slice(0, count) as folder (folder.path)}
      {@const gone = away && folder.usb}
      <li class:gone data-part={folder.usb ? "usb" : undefined}>
        <Icon name="folder" size={16} />
        <span class="text"><span class="name">{t(folder.name)}</span><span class="path">{folder.path}</span></span>
        <span class="badge">{t(gone ? "local.folder.missing" : folder.usb ? "onboarding.badgeUsb" : "onboarding.badgeThisPc")}</span>
      </li>
    {/each}
  </ul>
  <button class="add" data-part="add" onclick={addFolder}><Icon name="folder-plus" size={16} />{t("onboarding.addFolder")}</button>
</div>

<style>
  /* SettingsSection's card, with the folder rows of its Local source. */
  .card {
    border: 1px solid var(--line);
    border-radius: var(--radius-card);
    background: var(--surface-1);
    animation: sketch-in-card 380ms var(--ease-enter) backwards;
  }
  @keyframes sketch-in-card {
    from {
      opacity: 0;
      transform: translateY(14px);
    }
  }
  header {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 14px 16px;
    border-bottom: 1px solid var(--line);
  }
  .chip {
    display: grid;
    flex: none;
    place-items: center;
    width: 30px;
    height: 30px;
    border-radius: var(--radius-control);
    background: color-mix(in srgb, var(--accent) 14%, transparent);
    color: var(--accent);
  }
  strong {
    flex: 1;
    min-width: 0;
    font-size: 15px;
    font-weight: 650;
  }
  .state {
    display: inline-flex;
    flex: none;
  }
  h4 {
    margin: 0;
    padding: 14px 16px 4px;
    color: var(--text-muted);
    font-size: 11.5px;
    font-weight: 650;
    letter-spacing: 0.06em;
    text-transform: uppercase;
  }
  ul {
    display: flex;
    flex-direction: column;
    gap: 8px;
    margin: 0;
    padding: 6px 16px 0;
    list-style: none;
  }
  li {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 9px 12px;
    border: 1px solid var(--line);
    border-radius: var(--radius-control);
    background: var(--surface-2);
    animation: folder-in 260ms var(--ease-enter) backwards;
  }
  @keyframes folder-in {
    from {
      opacity: 0;
      transform: translateY(-8px);
    }
  }
  li > :global(svg) {
    flex: none;
    color: var(--text-muted);
  }
  .text {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-width: 0;
    line-height: 1.35;
  }
  .name,
  .path {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .path {
    color: var(--text-muted);
    font-size: 12px;
  }
  .badge {
    flex: none;
    padding: 2px 8px;
    border-radius: 999px;
    background: var(--surface-3);
    color: color-mix(in srgb, var(--text) 80%, transparent); /* on three layers of surface, muted is too faint */
    font-size: 12px;
    font-weight: 600;
    white-space: nowrap;
  }
  .gone .name {
    color: var(--text-muted);
  }
  .gone .badge {
    color: var(--warning);
  }
  .add {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    height: 38px;
    margin: 12px 16px 16px;
    padding: 0 14px;
    border-radius: var(--radius-control);
    background: var(--surface-key);
    box-shadow: var(--shadow-raised);
    font-size: 13.5px;
    font-weight: 500;
  }
  .add:hover {
    background: linear-gradient(var(--surface-2), var(--surface-2)), var(--surface-key);
  }
  .add :global(svg) {
    color: var(--text-muted);
  }
  @media (prefers-reduced-motion: reduce) {
    .card,
    li {
      animation: none;
    }
  }
</style>
