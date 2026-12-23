<script lang="ts">
  import { PARTS, toCss, type Board, type Line, type Point } from './marks.svelte'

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

  /** How wide a line is, as a part of the width of the picture, and in pixels at least. */
  const lineWidth = { part: 0.0035, least: 2 }

  /** How far the white edge of a line or a cursor goes. It sets them apart from what is below. */
  const EDGE = 1.25

  /**
   * Mice can report up to a thousand times a second. A line looks the same with a point every few
   * milliseconds, and does not get too long for the service so soon.
   */
  const POINT_GAP_MS = 7

  const FONT = '600 13px system-ui, sans-serif'

  let video: HTMLVideoElement
  let canvas: HTMLCanvasElement
  /** The pointer that the user draws with. Others do not count until it is released. */
  let drawingWith: number | undefined
  /** When the last point of the line was reported. */
  let lastPoint = 0
  /** Only news if it is another one. Or the picture would start over when someone comes near. */
  let source = $derived(stream)

  /** Where the picture is on the canvas. There can be empty space beside it, or above and below. */
  interface Area {
    x: number
    y: number
    width: number
    height: number
  }

  /** Not there until the first picture has arrived. */
  function pictureArea(): Area | undefined {
    const { videoWidth, videoHeight } = video
    const { clientWidth, clientHeight } = canvas
    if (!videoWidth || !clientWidth || !clientHeight) return
    const scale = Math.min(clientWidth / videoWidth, clientHeight / videoHeight)
    const [width, height] = [videoWidth * scale, videoHeight * scale]
    return { x: (clientWidth - width) / 2, y: (clientHeight - height) / 2, width, height }
  }

  /** The spot on the picture that a pointer is at. Beside the picture, it is the nearest one. */
  function spot({ clientX, clientY }: PointerEvent): { at: Point; isInside: boolean } | undefined {
    const area = pictureArea()
    if (!area) return
    const { left, top } = canvas.getBoundingClientRect()
    const x = (clientX - left - area.x) / area.width
    const y = (clientY - top - area.y) / area.height
    const part = (value: number) => Math.round(Math.min(Math.max(value, 0), 1) * PARTS)
    return { at: [part(x), part(y)], isInside: x >= 0 && x <= 1 && y >= 0 && y <= 1 }
  }

  function press(event: PointerEvent) {
    const pressed = spot(event)
    if (!board?.allowed.drawing || drawingWith !== undefined || event.button !== 0) return
    if (!pressed?.isInside) return
    drawingWith = event.pointerId
    // The line goes on when the pointer leaves the picture, and ends wherever it is released.
    canvas.setPointerCapture(event.pointerId)
    board.press(pressed.at)
  }

  function move(event: PointerEvent) {
    if (drawingWith === undefined) return point(event)
    if (drawingWith !== event.pointerId) return
    // Not every browser tells when a menu has opened over the picture, and taken the release.
    if (!event.buttons) return canvas.releasePointerCapture(event.pointerId)
    // Browsers only report once for each picture on the screen. These are all steps in between.
    const steps = event.getCoalescedEvents?.() ?? []
    const spots = [...steps.slice(0, -1), event].flatMap((step) => {
      // The last one always counts, so that the line does not end too early.
      if (step !== event && step.timeStamp - lastPoint < POINT_GAP_MS) return []
      lastPoint = step.timeStamp
      const found = spot(step)
      return found ? [found.at] : []
    })
    board?.drag(spots)
  }

  function point(event: PointerEvent) {
    const pointed = spot(event)
    board?.pointAt(pointed?.isInside ? pointed.at : null)
  }

  /** The browser always reports this at the end, also if it takes the pointer away. */
  function release(event: PointerEvent) {
    if (drawingWith !== event.pointerId) return
    drawingWith = undefined
    board?.release()
    // A finger does not point at anything any more once it is lifted.
    if (event.pointerType === 'mouse') point(event)
    else board?.pointAt(null)
  }

  function leave() {
    if (drawingWith === undefined) board?.pointAt(null)
  }

  // The user is on another share now, or on none.
  $effect(() => {
    const last = board
    return () => {
      drawingWith = undefined
      last?.release()
      last?.pointAt(null)
    }
  })

  /** Draws everything for as long as the share is on the page. */
  function start(element: HTMLCanvasElement) {
    canvas = element
    const context = canvas.getContext('2d')!
    /** What the last picture was made for. */
    let last = ''
    let lastBoard: Board | undefined
    let request = requestAnimationFrame(function frame() {
      request = requestAnimationFrame(frame)
      // Not the time of the frame, which can be from before the latest news.
      const now = performance.now()
      const area = pictureArea()
      const latest = JSON.stringify([area, canvas.clientWidth, canvas.clientHeight, devicePixelRatio])
      const isStill = !board || board.isStill(now)
      if (isStill && latest === last && board === lastBoard) return
      ;[last, lastBoard] = [latest, board]
      // This also makes it empty.
      canvas.width = Math.round(canvas.clientWidth * devicePixelRatio)
      canvas.height = Math.round(canvas.clientHeight * devicePixelRatio)
      context.scale(devicePixelRatio, devicePixelRatio)
      if (board && area) draw(context, board, area, now)
    })
    return () => cancelAnimationFrame(request)
  }

  function draw(context: CanvasRenderingContext2D, board: Board, area: Area, now: number) {
    const place = ([x, y]: Point): Point => [
      area.x + (x / PARTS) * area.width,
      area.y + (y / PARTS) * area.height,
    ]
    context.lineCap = context.lineJoin = 'round'
    for (const line of board.lines) drawLine(context, line, area, place, board.opacity(line, now))
    if (!isLarge) return
    context.font = FONT
    for (const [username, cursor] of board.cursors) {
      const [x, y] = place(cursor.at(now))
      const color = toCss(board.colorOf(username))
      drawArrow(context, x, y, color)
      drawName(context, x, y, username, color)
    }
    // The browser shows the pointer of the user already, and faster than this could.
    const { me, at } = board
    if (me && at) drawName(context, ...place(at), me, toCss(board.colorOf(me)))
  }

  function drawLine(
    context: CanvasRenderingContext2D,
    line: Line,
    area: Area,
    place: (point: Point) => Point,
    opacity: number,
  ) {
    const [first, ...rest] = line.points.map(place)
    if (!first) return
    const path = new Path2D()
    path.moveTo(...first)
    // Each point only pulls the line towards it, which makes corners round.
    for (const [index, [x, y]] of rest.entries()) {
      const next = rest[index + 1]
      if (next) path.quadraticCurveTo(x, y, (x + next[0]) / 2, (y + next[1]) / 2)
      else path.lineTo(x, y)
    }
    const width = Math.max(area.width * lineWidth.part, lineWidth.least)
    context.globalAlpha = opacity
    context.lineWidth = width + 2 * EDGE
    context.strokeStyle = '#fff'
    context.stroke(path)
    context.lineWidth = width
    context.strokeStyle = toCss(line.color)
    context.stroke(path)
    context.globalAlpha = 1
  }

  /** The tip is exactly at the spot. */
  function drawArrow(context: CanvasRenderingContext2D, x: number, y: number, color: string) {
    const arrow = new Path2D()
    const corners = [
      [0, 0],
      [0, 17],
      [4.5, 13],
      [11.5, 12],
    ] as const
    for (const [right, down] of corners) arrow.lineTo(x + right, y + down)
    arrow.closePath()
    context.lineWidth = 2 * EDGE
    context.strokeStyle = '#fff'
    context.stroke(arrow)
    context.fillStyle = color
    context.fill(arrow)
  }

  /** Below the cursor on the right, or on the other side if there is no room (CUR-1). */
  function drawName(
    context: CanvasRenderingContext2D,
    x: number,
    y: number,
    username: string,
    color: string,
  ) {
    const [width, height] = [context.measureText(username).width + 12, 20]
    const left = x + 12 + width <= canvas.clientWidth ? x + 12 : x - 6 - width
    const top = y + 16 + height <= canvas.clientHeight ? y + 16 : y - 6 - height
    const box = new Path2D()
    box.roundRect(left, top, width, height, 6)
    context.lineWidth = 2 * EDGE
    context.strokeStyle = '#fff'
    context.stroke(box)
    context.fillStyle = color
    context.fill(box)
    context.fillStyle = '#fff'
    context.textBaseline = 'middle'
    context.fillText(username, left + 6, top + height / 2 + 0.5)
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
      onpointerdown={press}
      onpointermove={move}
      onpointerleave={leave}
      onlostpointercapture={release}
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
