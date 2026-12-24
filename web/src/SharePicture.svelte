<script lang="ts">
  import { KeyboardPen, paint, Pen, type Area } from './drawing'
  import type { Board } from './marks.svelte'

  /**
   * A share with the lines on it. On the large one, the cursors show too, and the user can point
   * and draw (CUR-1, CUR-3). On a thumbnail, there is no room for the names.
   */
  let {
    stream,
    board,
    label,
    help,
    isLarge = false,
  }: {
    stream: MediaStream | undefined
    /** Not there until the service has told what is on the share. */
    board: Board | undefined
    /** What screen readers call the picture. Without one, they skip it. */
    label?: string
    /** The ID of the text that says how to point and draw with the keyboard. */
    help?: string
    isLarge?: boolean
  } = $props()

  let video: HTMLVideoElement
  let canvas: HTMLCanvasElement
  /** Only news if it is another one. Or the picture would start over when someone comes near. */
  let source = $derived(stream)

  /** Not there until the first picture has arrived. */
  function pictureArea(): Area | undefined {
    const { videoWidth, videoHeight } = video
    const { clientWidth, clientHeight } = canvas
    if (!videoWidth || !clientWidth || !clientHeight) return
    const scale = Math.min(clientWidth / videoWidth, clientHeight / videoHeight)
    const [width, height] = [videoWidth * scale, videoHeight * scale]
    return { x: (clientWidth - width) / 2, y: (clientHeight - height) / 2, width, height }
  }

  const pen = new Pen(
    () => canvas,
    pictureArea,
    () => board,
  )
  const keyboardPen = new KeyboardPen(() => board)

  // The user is on another share now, or on none.
  $effect(() => {
    const last = board
    return () => {
      keyboardPen.stop()
      pen.drop(last)
    }
  })

  function move(event: PointerEvent) {
    keyboardPen.stop()
    pen.move(event)
  }

  /** Shows everything for as long as the share is on the page. */
  function start(element: HTMLCanvasElement) {
    canvas = element
    return paint(canvas, {
      board: () => board,
      area: pictureArea,
      hasCursors: () => isLarge,
      // The browser shows the pointer already, and faster than this could.
      hasOwnName: () => isLarge,
      hasOwnArrow: () => keyboardPen.isInUse,
    })
  }
</script>

{#snippet picture()}
  <!-- Without the tab index, Tab would stop at every video in Firefox. -->
  <video
    tabindex="-1"
    autoplay
    playsinline
    muted
    aria-label={label}
    aria-hidden={!label}
    {@attach (element) => {
      video = element
      element.srcObject = source ?? null
    }}
  ></video>
{/snippet}

{#if isLarge}
  <!-- An application handles keys by itself, but Svelte does not know that. -->
  <!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
  <div
    class="picture on-picture"
    tabindex="0"
    role="application"
    aria-label="Point at {label}"
    aria-describedby={help}
    onkeydown={(event) => keyboardPen.press(event)}
    onblur={() => keyboardPen.leave()}
  >
    {@render picture()}
    <canvas
      class={{ drawing: board?.allowed.drawing }}
      aria-hidden="true"
      onpointerdown={(event) => pen.press(event)}
      onpointermove={move}
      onpointerleave={() => pen.leave()}
      onlostpointercapture={(event) => pen.release(event)}
      {@attach start}
    ></canvas>
  </div>
{:else}
  <div class="picture">
    {@render picture()}
    <canvas aria-hidden="true" {@attach start}></canvas>
  </div>
{/if}

<style>
  .picture {
    position: relative;
  }

  video,
  canvas {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
  }

  video {
    /* Never cut off, because there can be text up to the edge. */
    object-fit: contain;
  }

  .drawing {
    cursor: crosshair;
    /* A finger draws too, and does not move the page. */
    touch-action: none;
  }
</style>
