<script lang="ts">
  import Icon from "../../lib/components/Icon.svelte";
  import { useRemote } from "../context";
  import { art } from "../convert";
  import { t } from "../i18n.svelte";
  import { coverShape, type Shape, type ShapeChoice } from "../shape.svelte";
  import { theme, type ThemeChoice } from "../theme.svelte";

  /// What this phone keeps for itself: light or dark (RM2-D35), and the shape of the playing cover (RM2-D17), shown
  /// with that cover.
  const { store } = useRemote();
  const pc = $derived<Shape>(store.state?.coverShape ?? "disc");
  const picture = $derived(art(store.state?.current?.cover ?? null, 160));
  const names = $derived<Record<ShapeChoice, string>>({
    pc: t("settings.shape.pc"),
    disc: t("settings.shape.disc"),
    sleeve: t("settings.shape.sleeve"),
  });
  const looks = $derived<Record<ThemeChoice, string>>({
    phone: t("settings.theme.phone"),
    light: t("settings.theme.light"),
    dark: t("settings.theme.dark"),
  });
</script>

{#snippet cover(shape: Shape)}
  <span class="cover {shape}">
    {#if picture}<img src={picture} alt="" draggable="false" />{:else}<Icon name="music" size={20} />{/if}
    {#if shape === "disc"}<i></i>{/if}
  </span>
{/snippet}

<h3 id="theme">{t("settings.theme")}</h3>
<div class="choices themes" role="group" aria-labelledby="theme">
  {#each ["phone", "light", "dark"] as const as choice (choice)}
    <button aria-pressed={theme.choice === choice} onclick={() => theme.choose(choice)}>
      <span class="picture"><span class="phone {choice}"><i></i></span></span>
      <b>{looks[choice]}</b>
      {#if choice === "phone"}<small class="muted">{t("settings.theme.phoneNow", { theme: theme.phone })}</small>{/if}
    </button>
  {/each}
</div>

<h3 id="cover-shape">{t("settings.shape")}</h3>
<div class="choices shapes" role="group" aria-labelledby="cover-shape">
  {#each ["pc", "disc", "sleeve"] as const as choice (choice)}
    <button aria-pressed={coverShape.choice === choice} onclick={() => coverShape.choose(choice)}>
      <span class="picture">
        {#if choice === "pc"}<span class="screen">{@render cover(pc)}</span>{:else}{@render cover(choice)}{/if}
      </span>
      <b>{names[choice]}</b>
      {#if choice === "pc"}<small class="muted">{t("settings.shape.pcNow", { shape: pc })}</small>{/if}
    </button>
  {/each}
</div>

<style>
  h3 {
    margin: 14px 4px 10px;
    font-size: 15px;
  }
  .choices {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: 10px;
    margin-bottom: 8px;
  }
  button {
    display: flex;
    flex-direction: column;
    align-items: center;
    padding: 4px 4px 8px;
    border-radius: 14px;
    text-align: center;
    font-size: 13px;
    line-height: 1.3;
  }
  .picture {
    display: grid;
    place-items: center;
    width: 100%;
    height: 104px;
    margin-bottom: 8px;
    border-radius: 12px;
    background: var(--surface-key);
    box-shadow: var(--shadow-raised);
  }
  [aria-pressed="true"] .picture {
    background: color-mix(in srgb, var(--accent) 16%, transparent);
    box-shadow: inset 0 0 0 2px var(--accent);
  }
  b {
    font-weight: 650;
  }
  small {
    font-size: 12px;
  }
  .cover {
    position: relative;
    display: grid;
    place-items: center;
    width: 60px;
    height: 60px;
    overflow: hidden;
    border-radius: 6px;
    background: var(--surface-3);
    box-shadow: 0 4px 10px rgb(var(--drop-ink) / calc(0.35 * var(--drop-depth)));
  }
  .disc {
    border-radius: 50%;
  }
  img {
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .cover i {
    position: absolute;
    inset: 38%;
    border-radius: 50%;
    background: var(--vinyl);
    box-shadow: 0 0 0 1px var(--quality-tier);
  }
  /* A phone in that look: a cover, and the small player under it. */
  .phone {
    position: relative;
    width: 44px;
    height: 76px;
    border: 2px solid var(--text-muted);
    border-radius: 10px;
    background: linear-gradient(118deg, var(--remote-light) 50%, var(--remote-dark) 50.5%);
  }
  .phone.light {
    background: var(--remote-light);
  }
  .phone.dark {
    background: var(--remote-dark);
  }
  .phone i,
  .phone::after {
    content: "";
    position: absolute;
    left: 50%;
    translate: -50% 0;
  }
  .phone i {
    top: 14px;
    width: 24px;
    height: 24px;
    border-radius: 50%;
    background: var(--accent);
    box-shadow: 0 0 0 1px var(--text-muted);
  }
  .phone::after {
    bottom: 8px;
    width: 30px;
    height: 9px;
    border-radius: 4px;
    background: color-mix(in srgb, var(--remote-dark), var(--remote-light) 55%);
  }
  /* The PC's screen, on its foot. */
  .screen {
    position: relative;
    display: grid;
    place-items: center;
    width: min(84px, calc(100% - 12px));
    height: 58px;
    margin-bottom: 10px;
    border: 2px solid var(--text-muted);
    border-radius: 7px;
  }
  .screen::after {
    content: "";
    position: absolute;
    left: 50%;
    top: calc(100% + 2px);
    width: 30px;
    height: 7px;
    border-bottom: 2px solid var(--text-muted);
    background: linear-gradient(var(--text-muted), var(--text-muted)) center top / 2px 100% no-repeat;
    translate: -50% 0;
  }
  .screen .cover {
    width: 40px;
    height: 40px;
    border-radius: 4px;
  }
  .screen .disc {
    border-radius: 50%;
  }
  @media (forced-colors: active) {
    [aria-pressed="true"] .picture {
      border: 2px solid Highlight;
    }
    /* They are pictures of the two looks, not in the theme's colours. */
    .phone {
      forced-color-adjust: none;
    }
  }
</style>
