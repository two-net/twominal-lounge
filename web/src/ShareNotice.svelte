<script lang="ts">
  import { live } from './live.svelte'

  /**
   * Reminds the user that others see their screen, for as long as they do (SHR-4). Here they also
   * decide what others can do on it (CUR-5, CUR-7). On desktop, they can draw on the real screen
   * (CUR-4).
   */

  let { height = $bindable() }: { height: number } = $props()

  const { marks, overlay, voice } = live

  let board = $derived(voice.share && marks.on(live.username))

  function allowDrawing(drawing: boolean) {
    board?.allow({ drawing })
    if (!drawing) overlay.setDrawing(false)
  }

  /** Not every browser tells what the user has chosen. */
  const names: Record<string, string> = {
    monitor: 'your screen',
    window: 'a window',
    browser: 'a browser tab',
  }

  let what = $derived(names[voice.share?.surface ?? ''] ?? 'a screen or window')
</script>

<div class={{ notice: voice.share }} bind:offsetHeight={height}>
  <!-- This is always there, or screen readers would not say what is new in it. -->
  <p role="status">
    {#if voice.share}You are sharing {what} with everyone you are connected to.{/if}
  </p>
  {#if voice.share}
    {#if board}
      <label>
        <input
          type="checkbox"
          bind:checked={() => board.allowed.cursors, (cursors) => board.allow({ cursors })}
        />
        Others' cursors
      </label>
      <label>
        <input
          type="checkbox"
          bind:checked={() => board.allowed.drawing, allowDrawing}
        />
        Drawing
      </label>
      <label>
        <input
          type="checkbox"
          bind:checked={
            () => board.allowed.keeps_lines, (keeps_lines) => board.allow({ keeps_lines })
          }
        />
        Keep lines
      </label>
      {#if overlay.isOpen}
        <button
          disabled={!board.allowed.drawing}
          onclick={() => overlay.setDrawing(!overlay.isDrawing)}
        >
          {overlay.isDrawing ? 'Stop drawing' : 'Draw on your screen'}
        </button>
        <!-- Without the overlay, this is below the preview. -->
        <button onclick={() => board.erase()}>Erase my lines</button>
      {/if}
      <button onclick={() => board.clear()}>Clear all lines</button>
    {/if}
    <button onclick={() => voice.stopShare()}>Stop sharing</button>
  {/if}
</div>

<style>
  .notice {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: center;
    gap: 0.25rem 0.75rem;
    padding: 0.375rem 1rem;
    background: #8f1d2c;
    color: #fff;
    /* It looks the same in both themes, and so does everything in it. */
    color-scheme: dark;
  }

  /* In a small window, the page scrolls, and this stays, unless it would cover most of it. */
  @media (min-height: 30rem) {
    .notice {
      position: sticky;
      top: 0;
      z-index: 1;
    }
  }

  p {
    margin: 0;
    font-weight: bold;
  }

  label {
    display: flex;
    align-items: center;
    gap: 0.375rem;
  }

  input {
    margin: 0;
  }
</style>
