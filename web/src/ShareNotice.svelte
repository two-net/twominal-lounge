<script lang="ts">
  import { live } from './live.svelte'

  /** Reminds the user that others see their screen, for as long as they do (SHR-4). */

  const { voice } = live

  /** Not every browser tells what the user has chosen. */
  const names: Record<string, string> = {
    monitor: 'your screen',
    window: 'a window',
    browser: 'a browser tab',
  }

  let what = $derived(names[voice.share?.getSettings().displaySurface ?? ''] ?? 'a screen or window')
</script>

<div class={{ notice: voice.share }}>
  <!-- This is always there, or screen readers would not say what is new in it. -->
  <p role="status">
    {#if voice.share}You are sharing {what} with everyone you are connected to.{/if}
  </p>
  {#if voice.share}<button onclick={() => voice.stopShare()}>Stop sharing</button>{/if}
</div>

<style>
  .notice {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: center;
    gap: 0.25rem 0.75rem;
    /* In a small window, the page scrolls, and this stays. */
    position: sticky;
    top: 0;
    z-index: 1;
    padding: 0.375rem 1rem;
    background: #8f1d2c;
    color: #fff;
  }

  p {
    margin: 0;
    font-weight: bold;
  }
</style>
