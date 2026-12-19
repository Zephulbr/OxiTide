<script lang="ts">
  import type { SidebarRecordFade, SidebarRecordSize } from "../../api";
  import { appearance } from "../../appearance.svelte";
  import { t } from "../../i18n.svelte";
  import SidebarRecord from "../SidebarRecord.svelte";
  import Segmented from "./Segmented.svelte";

  /// Settings' sidebar record row (2026-12-19): a preview of a playing playlist row with the
  /// record as chosen, then the two choices, so the picture says what words would. Bars stand
  /// in for the name and the track count, so the preview has no sample text. The record turns
  /// while playback runs, like the sidebar's.
  let { playing, onerror }: { playing: boolean; onerror: (failure: unknown) => void } = $props();

  const SIZE_OPTIONS: { value: SidebarRecordSize; label: string }[] = [
    { value: "medium", get label() { return t("settings.opt.recordSize.medium"); } },
    { value: "large", get label() { return t("settings.opt.recordSize.large"); } },
  ];
  const FADE_OPTIONS: { value: SidebarRecordFade; label: string }[] = [
    { value: "long", get label() { return t("settings.opt.recordFade.long"); } },
    { value: "medium", get label() { return t("settings.opt.recordFade.medium"); } },
  ];
</script>

<div class="record-pick">
  <div class="well" aria-hidden="true">
    <div class="sample">
      <span class="cover"></span>
      <span class="lines"><span class="name"></span><span class="count"></span></span>
      <SidebarRecord {playing} />
    </div>
  </div>
  <div class="picks">
    <span class="key">{t("settings.sidebarRecord.size")}</span>
    <Segmented
      label={t("settings.sidebarRecordSize.label")}
      value={appearance.sidebarRecordSize}
      options={SIZE_OPTIONS}
      onchange={(value) => appearance.setSidebarRecordSize(value).catch(onerror)}
    />
    <span class="key">{t("settings.sidebarRecord.fade")}</span>
    <Segmented
      label={t("settings.sidebarRecordFade.label")}
      value={appearance.sidebarRecordFade}
      options={FADE_OPTIONS}
      onchange={(value) => appearance.setSidebarRecordFade(value).catch(onerror)}
    />
  </div>
</div>

<style>
  /* The preview beside the choices; under them once the row is too narrow. */
  .record-pick {
    display: flex;
    flex: 1 1 100%;
    flex-wrap: wrap;
    align-items: center;
    gap: 12px 18px;
    min-width: 0;
  }
  /* A well holding one row as the sidebar draws the playing playlist when it is also open
     (the accent tint, so the row's edge shows); the well runs on past that edge. */
  .well {
    flex: 1 1 200px;
    min-width: 0;
    max-width: 260px;
    padding: 8px 12px 8px 8px;
    border-radius: var(--radius-control);
    background: var(--surface-sunken);
    box-shadow: var(--shadow-sunken);
  }
  /* TreeRow's sizes: the cover at the density's row height, 7px padding, 11px gaps. */
  .sample {
    --tree-thumb: calc(var(--thumb-size) + 14px);
    --row-pad: 7px;
    display: flex;
    align-items: center;
    gap: 11px;
    padding: var(--row-pad);
    border-radius: var(--radius-control);
    background: color-mix(in srgb, var(--accent) 12%, transparent);
    color: var(--accent);
  }
  .cover {
    flex: none;
    width: var(--tree-thumb);
    height: var(--tree-thumb);
    border-radius: 6px;
    background: linear-gradient(
      135deg,
      color-mix(in srgb, var(--accent) 70%, var(--bg)),
      color-mix(in srgb, var(--accent) 25%, var(--bg))
    );
    box-shadow: var(--shadow-raised);
  }
  .lines {
    display: flex;
    flex: 1;
    flex-direction: column;
    gap: 5px;
    min-width: 0;
  }
  .name,
  .count {
    display: block;
    border-radius: 3px;
  }
  .name {
    width: 78%;
    height: 9px;
    background: currentColor;
    opacity: 0.85;
  }
  .count {
    width: 46%;
    height: 7px;
    background: var(--text-muted);
    opacity: 0.45;
  }
  .picks {
    display: grid;
    grid-template-columns: auto auto;
    align-items: center;
    gap: 8px 10px;
  }
  .key {
    color: var(--text-muted);
    font-size: 12.5px;
    font-weight: 600;
  }
  /* Windows contrast themes (A-3): the tints are forced away, so the stand-ins draw in
     GrayText and the row takes a frame. */
  @media (forced-colors: active) {
    .cover,
    .name,
    .count {
      forced-color-adjust: none;
      background: GrayText;
    }
    .sample {
      outline: 1px solid GrayText;
      outline-offset: -1px;
    }
  }
</style>
