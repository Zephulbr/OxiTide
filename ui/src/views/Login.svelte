<script lang="ts">
  import Logo from "../lib/components/Logo.svelte";
  import TidalSignInForm from "../lib/components/TidalSignInForm.svelte";
  import { t } from "../lib/i18n.svelte";
  // The full-screen login (1.x, and TIDAL the only source in use). Its sign-in controls
  // are the shared form, which the inline sign-in and onboarding use too.
  let {
    onLogin,
    message = "",
    authError = "",
  }: { onLogin: () => void; message?: string; authError?: string } = $props();
</script>

<div class="login">
  <div class="card lit">
    <Logo size={64} />
    <h1>{message || t("login.title")}</h1>
    <p class="intro muted">
      {t("login.intro")}
    </p>
    <TidalSignInForm {onLogin} {authError} />
  </div>
</div>

<style>
  /* Its own scroller (the body never scrolls): with the paste-back form, a
     session-expired message and an error, the card outgrows a short window. */
  .login {
    height: 100%;
    overflow-y: auto;
    display: grid;
    place-items: center;
    padding: 24px;
  }
  .card {
    width: min(440px, 100%);
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 28px;
    border-radius: var(--radius-card);
    box-shadow: 0 18px 48px rgb(var(--drop-ink) / calc(0.35 * var(--drop-depth)));
  }
  .card h1 {
    margin: 0;
    font-size: 26px;
  }
  .intro {
    margin: 0;
    line-height: 1.5;
  }
</style>
