<script lang="ts">
  import { live } from './live.svelte'

  live.connect()
</script>

<main>
  <h1>Twominal Lounge</h1>
  <p role="status">
    {#if live.status === 'connecting'}
      Connecting…
    {:else if live.status === 'connected'}
      Connected
    {:else if live.status === 'insecure'}
      This page is not encrypted. Open it at an address that starts with https.
    {:else}
      Cannot reach the lounge.
    {/if}
  </p>
  {#if live.status === 'disconnected'}
    <button onclick={() => live.connect()}>Try again</button>
  {/if}
</main>

<style>
  :global(:root) {
    color-scheme: light dark;
    font-family: system-ui, sans-serif;
  }

  main {
    max-width: 40rem;
    margin: 20vh auto 0;
    padding: 0 1rem;
    text-align: center;
  }

  button {
    font: inherit;
    padding: 0.5rem 1rem;
  }
</style>
