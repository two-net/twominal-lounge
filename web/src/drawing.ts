import { arrowKeys } from './keys'
import { directions } from './map'
import { PARTS, toCss, type Board, type Line, type Point } from './marks.svelte'

/** Where the shared picture is on the canvas. There can be empty space around it. */
export interface Area {
  x: number
  y: number
  width: number
  height: number
}

/** How wide a line is, as a part of the width of the picture, and in pixels at least. */
const lineWidth = { part: 0.0035, least: 2 }

/** How far the white edge of a line or a cursor goes. It sets them apart from what is below. */
const EDGE = 1.25

/**
 * Mice can report up to a thousand times a second. A line looks the same with a point every few
 * milliseconds, and does not get too long for the service so soon.
 */
const POINT_GAP_MS = 7

/** How far an arrow key moves the cursor, as a part of the width or height, and with Shift. */
const STEP = { small: 0.005, large: 0.05 }

const FONT = '600 13px system-ui, sans-serif'

/** Lets the user point and draw on a canvas with a share on it (CUR-1, CUR-3). */
export class Pen {
  /** The pointer that the user draws with. Others do not count until it is released. */
  #drawingWith: number | undefined
  /** When the last point of the line was reported. */
  #lastPoint = 0
  #canvas: () => HTMLCanvasElement
  #area: () => Area | undefined
  #board: () => Board | undefined

  /** The area is not there until the first picture has arrived. */
  constructor(
    canvas: () => HTMLCanvasElement,
    area: () => Area | undefined,
    board: () => Board | undefined,
  ) {
    this.#canvas = canvas
    this.#area = area
    this.#board = board
  }

  /** The spot on the picture that a pointer is at. Beside the picture, it is the nearest one. */
  #spot(event: PointerEvent): { at: Point; isInside: boolean } | undefined {
    const area = this.#area()
    if (!area) return
    const { left, top } = this.#canvas().getBoundingClientRect()
    const x = (event.clientX - left - area.x) / area.width
    const y = (event.clientY - top - area.y) / area.height
    return { at: toPoint(x, y), isInside: x >= 0 && x <= 1 && y >= 0 && y <= 1 }
  }

  press(event: PointerEvent) {
    const pressed = this.#spot(event)
    const board = this.#board()
    if (!board?.allowed.drawing || this.#drawingWith !== undefined || event.button !== 0) return
    if (!pressed?.isInside) return
    this.#drawingWith = event.pointerId
    // The line goes on when the pointer leaves the picture, and ends wherever it is released.
    this.#canvas().setPointerCapture(event.pointerId)
    board.press(pressed.at)
  }

  move(event: PointerEvent) {
    if (this.#drawingWith === undefined) return this.#point(event)
    if (this.#drawingWith !== event.pointerId) return
    // Not every browser tells when a menu has opened over the picture, and taken the release.
    if (!event.buttons) return this.#canvas().releasePointerCapture(event.pointerId)
    // Browsers only report once for each picture on the screen. These are all steps in between.
    const steps = event.getCoalescedEvents?.() ?? []
    const spots = [...steps.slice(0, -1), event].flatMap((step) => {
      // The last one always counts, so that the line does not end too early.
      if (step !== event && step.timeStamp - this.#lastPoint < POINT_GAP_MS) return []
      this.#lastPoint = step.timeStamp
      const found = this.#spot(step)
      return found ? [found.at] : []
    })
    this.#board()?.drag(spots)
  }

  #point(event: PointerEvent) {
    const pointed = this.#spot(event)
    this.#board()?.pointAt(pointed?.isInside ? pointed.at : null)
  }

  /** The browser always reports this at the end, also if it takes the pointer away. */
  release(event: PointerEvent) {
    if (this.#drawingWith !== event.pointerId) return
    this.#drawingWith = undefined
    this.#board()?.release()
    // A finger does not point at anything any more once it is lifted.
    if (event.pointerType === 'mouse') this.#point(event)
    else this.#board()?.pointAt(null)
  }

  leave() {
    if (this.#drawingWith === undefined) this.#board()?.pointAt(null)
  }

  /** The user cannot go on with this share. */
  drop(board: Board | undefined) {
    this.#drawingWith = undefined
    board?.release()
    board?.pointAt(null)
  }
}

/** Lets the user do the same with the keyboard (ACS-1). */
export class KeyboardPen {
  /** Whether the user points with it. There is no pointer of the system then. */
  isInUse = false
  #isDrawing = false
  #board: () => Board | undefined

  constructor(board: () => Board | undefined) {
    this.#board = board
  }

  press(event: KeyboardEvent) {
    const board = this.#board()
    // These belong to the browser.
    if (!board || event.ctrlKey || event.metaKey || event.altKey) return
    if (event.code === 'Escape') return this.leave()
    const facing = arrowKeys[event.code]
    if (!facing && event.code !== 'Space') return
    // It would scroll the page.
    event.preventDefault()
    this.isInUse = true
    const from = board.at ?? toPoint(0.5, 0.5)
    if (!facing) {
      if (!event.repeat) this.#toggleLine(board, from)
      return
    }
    const step = event.shiftKey ? STEP.large : STEP.small
    const { x, y } = directions[facing]
    const to = toPoint(from[0] / PARTS + x * step, from[1] / PARTS + y * step)
    if (this.#isDrawing) board.drag([to])
    else board.pointAt(to)
  }

  #toggleLine(board: Board, at: Point) {
    this.#isDrawing = !this.#isDrawing && board.allowed.drawing
    board.pointAt(at)
    if (this.#isDrawing) board.press(at)
    else board.release()
  }

  /** The user goes on with something else, such as a mouse. */
  stop() {
    if (this.#isDrawing) this.#board()?.release()
    this.#isDrawing = this.isInUse = false
  }

  /** The user does not point at the share any more. */
  leave() {
    if (!this.isInUse) return
    this.stop()
    this.#board()?.pointAt(null)
  }
}

/** Turns parts of the width and the height into a spot, which is always on the picture. */
export function toPoint(x: number, y: number): Point {
  const part = (value: number) => Math.round(Math.min(Math.max(value, 0), 1) * PARTS)
  return [part(x), part(y)]
}

/** What is painted, and where. This asks again for every picture. */
interface Subject {
  board: () => Board | undefined
  /** Not there until the first picture has arrived. */
  area: () => Area | undefined
  /** Whether the cursors of others show. */
  hasCursors: () => boolean
  /** Whether the name of the user goes along with their pointer. */
  hasOwnName: () => boolean
  /** Whether they point without a pointer of the system, so that there has to be one here. */
  hasOwnArrow: () => boolean
}

/** Keeps painting the cursors and lines on a share, until the returned function is called. */
export function paint(canvas: HTMLCanvasElement, subject: Subject): () => void {
  const context = canvas.getContext('2d')!
  /** What the last picture was made for. */
  let last = ''
  let lastBoard: Board | undefined
  let request = requestAnimationFrame(function frame() {
    request = requestAnimationFrame(frame)
    // Not the time of the frame, which can be from before the latest news.
    const now = performance.now()
    const [board, area] = [subject.board(), subject.area()]
    const { clientWidth, clientHeight } = canvas
    const has = {
      cursors: subject.hasCursors(),
      ownName: subject.hasOwnName(),
      ownArrow: subject.hasOwnArrow(),
    }
    const latest = JSON.stringify([area, clientWidth, clientHeight, devicePixelRatio, has])
    const isStill = !board || board.isStill(now)
    if (isStill && latest === last && board === lastBoard) return
    ;[last, lastBoard] = [latest, board]
    // This also makes it empty.
    canvas.width = Math.round(clientWidth * devicePixelRatio)
    canvas.height = Math.round(clientHeight * devicePixelRatio)
    context.scale(devicePixelRatio, devicePixelRatio)
    if (!board || !area) return
    const place = ([x, y]: Point): Point => [
      area.x + (x / PARTS) * area.width,
      area.y + (y / PARTS) * area.height,
    ]
    context.lineCap = context.lineJoin = 'round'
    for (const line of board.lines) drawLine(context, line, area, place, board.opacity(line, now))
    context.font = FONT
    if (has.cursors) {
      for (const [username, cursor] of board.cursors) {
        const [x, y] = place(cursor.at(now))
        const color = toCss(board.colorOf(username))
        // Their pointer is in the picture already.
        const isThere = board.hasPointer && username === board.sharer
        if (!isThere) drawArrow(context, x, y, color)
        drawName(context, x, y, username, color)
      }
    }
    const { me, at } = board
    if (!at) return
    if (has.ownArrow) drawArrow(context, ...place(at), toCss(board.ownColor))
    if (has.ownName && me) drawName(context, ...place(at), me, toCss(board.ownColor))
  })
  return () => cancelAnimationFrame(request)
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
  const { clientWidth, clientHeight } = context.canvas
  const [width, height] = [context.measureText(username).width + 12, 20]
  const left = x + 12 + width <= clientWidth ? x + 12 : x - 6 - width
  const top = y + 16 + height <= clientHeight ? y + 16 : y - 6 - height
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
