<script lang="ts">
  import { untrack } from "svelte";
  import { accentPalette } from "../../accentPalettes";
  import { cleanCode, fromCode, toCode, type Picked } from "../../accentPicker";
  import type { AccentSource, CoverPalette } from "../../api";
  import { appearance, DEFAULT_ACCENT } from "../../appearance.svelte";
  import { formatPercent } from "../../format";
  import { t } from "../../i18n.svelte";
  import Icon from "../Icon.svelte";
  import ColorStrip from "./pictures/ColorStrip.svelte";
  import PictureTiles from "./PictureTiles.svelte";
  import SettingRow from "./SettingRow.svelte";
  import Slider from "./Slider.svelte";
  import Toggle from "./Toggle.svelte";

  /// The accent's source and what belongs to it (TA-D4; plan P-9): the cover with or without its
  /// second colour, the desktop's accent, a colour of the user's own, or the brand's.
  let { onerror }: { onerror: (error: unknown) => void } = $props();

  // Only a desktop that has an accent is offered as a source.
  appearance.askSystemAccent();

  const source = $derived(appearance.accentSetting);
  const options = $derived<{ value: AccentSource; label: string }[]>([
    { value: "cover", label: t("settings.opt.accent.cover") },
    ...(appearance.systemAccent || source === "system"
      ? [{ value: "system" as const, label: t("settings.opt.accent.system") }]
      : []),
    { value: "custom", label: t("settings.opt.accent.custom") },
    { value: "oxitide", label: "OxiTide" },
  ]);
  const help = $derived.by(() => {
    if (source === "cover") return t("settings.accent.help.cover");
    if (source === "custom") return t("settings.accent.help.custom");
    if (source === "oxitide") return t("settings.accent.help.oxitide");
    return appearance.systemAccent === null ? t("settings.accent.help.noSystem") : t("settings.accent.help.system");
  });

  /// The custom colour while a slider moves; the page takes it when the slider is let go.
  let draft = $state<string | null>(null);
  const custom = $derived(draft ?? appearance.accentCustom);

  /// What the page makes of a colour, once the backend has answered.
  function fitted(color: () => string | null | undefined) {
    let palette = $state.raw<CoverPalette | null>(null);
    $effect(() => {
      const code = color();
      if (!code) return;
      let current = true;
      accentPalette(code, appearance.accentLook).then(
        (next) => {
          if (current) palette = next;
        },
        () => {},
      );
      return () => (current = false);
    });
    return {
      get palette() {
        return palette;
      },
    };
  }
  const ofCustom = fitted(() => custom);
  const ofSystem = fitted(() => appearance.systemAccent);

  function colors(of: AccentSource): { main: string; tier: string } {
    if (of === "cover") {
      const second = appearance.dynamicColorSetting !== "accent";
      return { main: "var(--source-local)", tier: second ? "var(--source-tidal)" : "var(--accent-brand)" };
    }
    if (of === "oxitide") return { main: "var(--accent-brand)", tier: "var(--accent-brand)" };
    const palette = (of === "custom" ? ofCustom : ofSystem).palette;
    const plain = of === "custom" ? custom : (appearance.systemAccent ?? "var(--accent-brand)");
    return { main: palette?.primary ?? plain, tier: palette?.tertiary ?? plain };
  }

  let picked = $state<Picked>(fromCode(DEFAULT_ACCENT)!);
  let typed = $state("");
  let wrong = $state(false);
  // The sliders and the field follow the stored colour: at first, after a mode change, and after a
  // code was typed. A colour the sliders made already has their positions.
  $effect.pre(() => {
    const code = appearance.accentCustom;
    typed = code;
    wrong = false;
    untrack(() => {
      if (toCode(picked) !== code) picked = fromCode(code, picked) ?? picked;
    });
  });

  /// A colour from the sliders. Near black and near white no hue shows, so they start from a
  /// lightness that has colours.
  function slide(change: Partial<Picked>): string {
    picked = { ...picked, ...change, l: Math.min(0.88, Math.max(0.4, picked.l)) };
    return toCode(picked);
  }
  function preview(change: Partial<Picked>) {
    draft = slide(change);
    typed = draft;
  }
  function store(code: string) {
    wrong = false;
    appearance
      .setAccentCustom(code)
      .catch(onerror)
      .finally(() => (draft = null));
  }
  function storeTyped() {
    const code = cleanCode(typed);
    wrong = code === null;
    if (code !== null && code !== appearance.accentCustom) store(code);
    else if (code !== null) typed = code;
  }

  const shown = $derived(ofCustom.palette?.primary ?? custom);
  const moved = $derived(ofCustom.palette !== null && shown !== custom);
</script>

{#snippet fit()}
  <span class="fit">
    <span class="dot" style:background={custom}></span>
    <Icon name="arrow-right" size={14} />
    <span class="dot" style:background={shown}></span>
    {appearance.resolvedTheme === "light" ? t("settings.accentCustom.darker") : t("settings.accentCustom.lighter")}
  </span>
{/snippet}

<SettingRow id="accent-color" label={t("settings.accent.label")} description={help} stacked expand>
  <PictureTiles
    label={t("settings.accent.label")}
    value={source}
    {options}
    onchange={(value) => appearance.setAccent(value).catch(onerror)}
  >
    {#snippet picture(of)}<ColorStrip source={of} {...colors(of)} />{/snippet}
  </PictureTiles>
</SettingRow>
{#if source === "cover"}
  <SettingRow
    id="accent-second" label={t("settings.accentSecond.label")}
    description={t("settings.accentSecond.description")}
    tag="label" expand
  >
    <Toggle
      label={t("settings.accentSecond.label")}
      checked={appearance.dynamicColorSetting === "full"}
      onchange={(on) => appearance.setDynamicColor(on ? "full" : "accent").catch(onerror)}
    />
  </SettingRow>
{:else if source === "custom"}
  <SettingRow id="accent-custom" label={t("settings.accentCustom.label")} below={moved ? fit : undefined} stacked expand>
    <div class="picker" style:--hue={picked.hue} style:--now={custom}>
      <span class="name" aria-hidden="true">{t("settings.accentCustom.hue")}</span>
      <div class="hue">
        <Slider
          label={t("settings.accentCustom.hue")}
          min={0} max={359} step={1}
          width={400}
          value={picked.hue}
          format={(v) => `${v}°`}
          oninput={(hue) => preview({ hue })}
          oncommit={(hue) => store(slide({ hue }))}
        />
      </div>
      <span class="name" aria-hidden="true">{t("settings.accentCustom.strength")}</span>
      <Slider
        label={t("settings.accentCustom.strength")}
        min={0} max={100} step={1}
        width={400}
        value={picked.strength}
        format={formatPercent}
        oninput={(strength) => preview({ strength })}
        oncommit={(strength) => store(slide({ strength }))}
      />
      <span class="name" aria-hidden="true">{t("settings.accentCustom.code")}</span>
      <span class="code">
        <span class="dot" style:background={custom}></span>
        <input
          class="search-input"
          class:wrong
          type="text"
          spellcheck="false"
          autocomplete="off"
          maxlength="9"
          aria-label={t("settings.accentCustom.code")}
          aria-invalid={wrong}
          aria-describedby={wrong ? "accent-code-problem" : undefined}
          bind:value={typed}
          onchange={storeTyped}
          onkeydown={(event) => event.key === "Enter" && storeTyped()}
        />
      </span>
      {#if wrong}
        <p id="accent-code-problem" class="problem" role="alert">{t("settings.accentCustom.wrongCode")}</p>
      {/if}
    </div>
  </SettingRow>
{/if}

<style>
  .picker {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr);
    align-items: center;
    gap: 8px 14px;
    width: min(460px, 100%);
  }
  .name {
    color: var(--text-muted);
    font-size: 13px;
  }
  /* The hue slider shows its colours: the well is the wheel laid flat, the plate only its end. */
  .hue :global(.well) {
    background: linear-gradient(in oklch longer hue to right, oklch(0.75 0.13 0), oklch(0.75 0.13 360));
  }
  .hue :global(.fill) {
    left: calc((100% - var(--thumb)) * var(--hi) + 2px);
    width: calc(var(--thumb) - 4px);
    background: oklch(0.75 0.13 var(--hue));
  }
  .code {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .code input {
    width: 12ch;
    font-variant-numeric: tabular-nums;
  }
  .code input.wrong {
    border-color: var(--danger);
  }
  .problem {
    grid-column: 2;
    margin: 0;
    color: var(--danger);
    font-size: 13px;
  }
  .dot {
    flex: none;
    width: 20px;
    height: 20px;
    border-radius: 50%;
    box-shadow: inset 0 0 0 1px var(--line);
  }
  .fit {
    display: flex;
    align-items: center;
    gap: 8px;
    color: var(--text-muted);
    font-size: 13px;
  }
</style>
