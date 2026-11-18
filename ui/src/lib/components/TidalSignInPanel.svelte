<script lang="ts">
  import TidalSignInForm from "./TidalSignInForm.svelte";
  import { t } from "../i18n.svelte";
  /// TIDAL's pages while TIDAL is signed out and another source is on (V2-D36): the
  /// same sign-in as the full-screen login, in the page's own area.
  let {
    intro,
    onLogin,
    authError = "",
  }: { intro: string; onLogin: () => void; authError?: string } = $props();
</script>

<section class="panel lit">
  <h2>{t("login.title")}</h2>
  <p class="intro">{intro}</p>
  <TidalSignInForm {onLogin} {authError} />
</section>

<style>
  .panel {
    width: min(440px, 100%);
    margin: 48px auto 0;
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 24px;
    border-radius: var(--radius-card);
  }
  .panel h2 {
    margin: 0;
    font-size: 22px;
  }
  .intro {
    margin: 0;
    color: var(--text-muted);
    line-height: 1.5;
  }
</style>
