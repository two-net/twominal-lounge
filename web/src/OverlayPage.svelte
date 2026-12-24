<script lang="ts">
  import { Channel, invoke } from '@tauri-apps/api/core'
  import { paint, Pen, toPoint, type Area } from './drawing'
  import { Board } from './marks.svelte'
  import { CHANNEL, type FromOverlay, type ToOverlay } from './overlay.svelte'

  /**
   * The cursors and lines on top of the real screen or window that the user shares (CUR-8). The
   * desktop app keeps this exactly on it, so that every mark is where viewers see it (CUR-6). It
   * also tells where the user points, because clicks and moves only arrive here while they draw
   * (CUR-4).
   */

  const channel = new BroadcastChannel(CHANNEL)
  let canvas: HTMLCanvasElement
  let board = $state.raw<Board>()
  let isDrawing = $state(false)

  function tell(message: FromOverlay) {
    channel.postMessage(message)
  }

  channel.onmessage = ({ data }: MessageEvent<ToOverlay>) => {
    switch (data.type) {
      case 'welcome': {
        const { username, fadeSeconds } = data
        board = new Board(username, {
          send: (_, action) => tell({ type: 'mark', action }),
          username: () => username,
          fadeSeconds: () => fadeSeconds,
        })
        const onPoint = new Channel<[x: number, y: number] | null>((spot) => {
          board?.pointAt(spot && toPoint(...spot))
        })
        invoke('follow_share', { onPoint })
        break
      }
      case 'marks':
        board?.receive(data.news)
        break
      case 'drawing':
        isDrawing = data.isOn
        // Nothing tells about the release any more.
        if (!isDrawing) board?.release()
        break
    }
  }

  /** The whole window, once it is where it should be. */
  function area(): Area | undefined {
    const { clientWidth: width, clientHeight: height } = canvas
    return width && height ? { x: 0, y: 0, width, height } : undefined
  }

  const pen = new Pen(
    () => canvas,
    area,
    () => (isDrawing ? board : undefined),
  )

  function start(element: HTMLCanvasElement) {
    canvas = element
    tell({ type: 'ready' })
    return paint(canvas, {
      board: () => board,
      area,
      hasCursors: () => true,
      // At all other times, it would only be in the way.
      hasOwnName: () => isDrawing,
      hasOwnArrow: () => false,
    })
  }
</script>

<canvas
  class={{ drawing: isDrawing }}
  aria-hidden="true"
  onpointerdown={(event) => pen.press(event)}
  onpointermove={(event) => pen.move(event)}
  onlostpointercapture={(event) => pen.release(event)}
  {@attach start}
></canvas>
{#if isDrawing}
  <div class="bar">
    <span>Press and drag to draw.</span>
    <button onclick={() => board?.erase()}>Erase my lines</button>
    <button onclick={() => tell({ type: 'stop_drawing' })}>Stop drawing</button>
  </div>
{/if}

<style>
  :global(html),
  :global(body) {
    height: 100%;
    margin: 0;
    overflow: hidden;
    background: transparent;
    font: 0.875rem system-ui, sans-serif;
    user-select: none;
  }

  canvas {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
  }

  .drawing {
    cursor: crosshair;
    /* A finger draws too, and does not move the page. */
    touch-action: none;
  }

  .bar {
    position: absolute;
    /* Below the menu bar of a Mac, and the title of a window */
    top: 3rem;
    left: 50%;
    translate: -50%;
    display: flex;
    align-items: center;
    gap: 0.5rem;
    padding: 0.375rem 0.75rem;
    border-radius: 0.75rem;
    background: #8f1d2c;
    color: #fff;
    white-space: nowrap;
  }

  button {
    font: inherit;
  }
</style>
