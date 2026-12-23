<script lang="ts">
  import { paint, Pen, type Area } from './drawing'
  import type { Board } from './marks.svelte'

  /**
   * A share with the lines on it. On the large one, the cursors show too, and the user can point
   * and draw (CUR-1, CUR-3). On a thumbnail, there is no room for the names.
   */
  let {
    stream,
    board,
    label,
    isLarge = false,
  }: {
    stream: MediaStream | undefined
    /** Not there until the service has told what is on the share. */
    board: Board | undefined
    /** What screen readers call the picture. Without one, they skip it. */
    label?: string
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

  // The user is on another share now, or on none.
  $effect(() => {
    const last = board
    return () => pen.drop(last)
  })

  /** Shows everything for as long as the share is on the page. */
  function start(element: HTMLCanvasElement) {
    canvas = element
    return paint(canvas, {
      board: () => board,
      area: pictureArea,
      hasCursors: () => isLarge,
      // The browser shows the pointer already, and faster than this could.
      hasOwnName: () => isLarge,
    })
  }
</script>

<div class="picture">
  <video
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
  <!-- Drawing is only possible with a pointer, and everything else has buttons. -->
  {#if isLarge}
    <canvas
      class={{ drawing: board?.allowed.drawing }}
      aria-hidden="true"
      onpointerdown={(event) => pen.press(event)}
      onpointermove={(event) => pen.move(event)}
      onpointerleave={() => pen.leave()}
      onlostpointercapture={(event) => pen.release(event)}
      {@attach start}
    ></canvas>
  {:else}
    <canvas aria-hidden="true" {@attach start}></canvas>
  {/if}
</div>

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
