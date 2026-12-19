<script lang="ts">
  // One line of release notes with its inline formatting: **bold**, `code`
  // and https: links, as tokens rendered as text (never as HTML). Links open
  // in the browser.
  import { api } from "../api";
  import { inlineTokens } from "../releaseNotes";

  let { text }: { text: string } = $props();

  function open(event: MouseEvent, url: string) {
    event.preventDefault();
    void api.openExternal(url).catch(() => {});
  }
</script>

{#each inlineTokens(text) as token, k (k)}{#if token.kind === "bold"}<strong>{token.text}</strong>{:else if token.kind === "code"}<code>{token.text}</code>{:else if token.kind === "link"}<a href={token.href} onclick={(e) => open(e, token.href)}>{token.text}</a>{:else}{token.text}{/if}{/each}
