import { character } from './map'

const INK = '#2e2636'

/** How far walls and furniture rise above their tile, in tiles. */
const WALL_HEIGHT = 0.5
const SHELF_HEIGHT = 0.75

/** What a sprite covers around its tile, in tiles. */
export const margin = { top: 1, side: 0.25, bottom: 0.1 }

/**
 * Draws the wall or the furniture on a tile, whose top left corner is at 0, 0 and
 * whose sides are 1 long. These are the characters in `map.json`:
 *
 * - `#` is a wall, and `b` is a bookcase.
 * - `T` is a table, and `k` is a counter.
 * - `v`, `^`, `<` and `>` are chairs, and point to where the person on them looks.
 * - `d`, `u`, `l` and `r` are sofas that look down, up, left and right.
 * - `f` is the fountain, and `p` is a plant.
 * - `X` is a dummy. It moves, so `drawDummyStand` and `drawDummy` draw it.
 *
 * With `isFront`, this only draws the part of a chair or a sofa that is in front of
 * the person on it.
 */
export function drawFurniture(
  context: CanvasRenderingContext2D,
  x: number,
  y: number,
  isFront = false,
) {
  const kind = character(x, y)
  /** Whether the same piece goes on at a side. */
  const same: Sides = {
    up: character(x, y - 1) === kind,
    down: character(x, y + 1) === kind,
    left: character(x - 1, y) === kind,
    right: character(x + 1, y) === kind,
  }
  context.lineWidth = 0.035
  context.strokeStyle = INK
  context.lineJoin = 'round'
  context.lineCap = 'round'

  switch (kind) {
    case '#':
      return block(context, same, WALL_HEIGHT, '#525a7d', '#8b93b8')
    case 'b':
      block(context, same, SHELF_HEIGHT, '#a8754a', '#7d5232')
      return books(context, x)
    case 'k':
      return block(context, same, 0.35, '#f3ead9', '#c08a5b')
    case 'T':
      return block(context, same, 0.2, '#dca66f', '#a8744a', 0.04)
    case 'f':
      block(context, same, 0.15, '#c5cbdb', '#9aa2ba', 0.02)
      return water(context, same)
    case 'p':
      return plant(context)
    case 'v':
    case '^':
    case '<':
    case '>':
      return chair(context, kind, isFront)
    case 'd':
    case 'u':
    case 'l':
    case 'r':
      return sofa(context, kind, same, isFront)
  }
}

interface Sides {
  up: boolean
  down: boolean
  left: boolean
  right: boolean
}

function shape(
  context: CanvasRenderingContext2D,
  fill: string,
  [x, y, width, height]: [number, number, number, number],
  radius: number | number[] = 0,
) {
  context.fillStyle = fill
  context.beginPath()
  context.roundRect(x, y, width, height, radius)
  context.fill()
}

/** Something with a flat top, which can go on over many tiles. */
function block(
  context: CanvasRenderingContext2D,
  same: Sides,
  height: number,
  top: string,
  front: string,
  gap = 0,
) {
  const left = same.left ? 0 : gap
  const right = same.right ? 1 : 1 - gap
  const back = -height + (same.up ? 0 : gap)
  const edge = 1 - height
  if (!same.down) shape(context, front, [left, edge, right - left, height])
  // What goes on is drawn over the next tile too, or thin gaps would show.
  const [overlapX, overlapY] = [same.right ? 0.05 : 0, same.down ? 0.05 : 0]
  shape(context, top, [left, back, right - left + overlapX, edge - back + overlapY])

  const bottom = same.down ? edge : 1
  context.beginPath()
  if (!same.up) line(context, left, back, right, back)
  if (!same.left) line(context, left, back, left, bottom)
  if (!same.right) line(context, right, back, right, bottom)
  if (!same.down) {
    line(context, left, edge, right, edge)
    line(context, left, 1, right, 1)
  }
  context.stroke()
}

function line(context: CanvasRenderingContext2D, x1: number, y1: number, x2: number, y2: number) {
  context.moveTo(x1, y1)
  context.lineTo(x2, y2)
}

function books(context: CanvasRenderingContext2D, x: number) {
  const colors = ['#e0524d', '#f5c93f', '#4b7fe0', '#4da56b', '#8f63d2', '#f0893e', '#f5f3ee']
  for (const [shelf, y] of [0.32, 0.66].entries()) {
    shape(context, '#4d3323', [0.08, y, 0.84, 0.28])
    for (let book = 0; book < 6; book++) {
      const index = x * 5 + shelf * 3 + book * 2
      const height = 0.18 + 0.03 * (index % 4)
      shape(context, colors[index % colors.length]!, [
        0.11 + book * 0.13,
        y + 0.28 - height,
        0.11,
        height,
      ])
    }
  }
}

function water(context: CanvasRenderingContext2D, same: Sides) {
  const [left, top] = [same.left ? 0 : 0.18, same.up ? -0.15 : 0.05]
  const [right, bottom] = [same.right ? 1 : 0.82, same.down ? 1 : 0.68]
  const [overlapX, overlapY] = [same.right ? 0.05 : 0, same.down ? 0.05 : 0]
  shape(context, '#6fc3e6', [left, top, right - left + overlapX, bottom - top + overlapY])
  context.save()
  context.strokeStyle = '#c9edfa'
  context.beginPath()
  line(context, 0.3, 0.2, 0.55, 0.2)
  line(context, 0.5, 0.48, 0.72, 0.48)
  context.stroke()
  context.restore()
  context.beginPath()
  if (!same.up) line(context, left, top, right, top)
  if (!same.down) line(context, left, bottom, right, bottom)
  if (!same.left) line(context, left, top, left, bottom)
  if (!same.right) line(context, right, top, right, bottom)
  context.stroke()
}

/**
 * Draws the closed door of a meeting room, on the edge between a tile and the one above
 * it. The top left corner of the tile is at 0, 0, and its sides are 1 long.
 */
export function drawDoor(context: CanvasRenderingContext2D) {
  context.lineWidth = 0.035
  context.strokeStyle = INK
  context.lineJoin = 'round'
  outlined(context, '#a8754a', [0.02, -0.75, 0.96, 0.85], 0.04)
  for (const left of [0.12, 0.54]) outlined(context, '#c08a5b', [left, -0.65, 0.34, 0.65], 0.03)
  context.save()
  context.translate(0.5, -0.3)
  context.scale(0.17, 0.17)
  drawLock(context, '#f5d04c', INK)
  context.restore()
}

/** Where a dummy is fixed to its stand, and moves around, in tiles. */
export const dummyPivot = { x: 0.5, y: 0.66 }

/** Draws what stays where it is of a dummy, also while the rest of it is down. */
export function drawDummyStand(context: CanvasRenderingContext2D) {
  prepare(context)
  shadow(context, 0.88, 0.38)
  outlined(context, '#8a5a3a', [0.16, 0.76, 0.68, 0.13], 0.05)
  outlined(context, '#a8744a', [0.43, 0.6, 0.14, 0.2], 0.03)
}

/** Draws the rest of a dummy: a sack of straw with a target on it. */
export function drawDummy(context: CanvasRenderingContext2D) {
  prepare(context)
  const [sack, straw] = ['#e0bd86', '#f2cf5b']
  outlined(context, '#a8744a', [0.44, 0.3, 0.12, 0.36], 0.03)
  // The arms are one stick with straw at both ends.
  outlined(context, '#a8744a', [-0.02, -0.02, 1.04, 0.11], 0.05)
  for (const x of [0, 1]) round(context, straw, x, 0.035, 0.09)
  outlined(context, sack, [0.24, -0.12, 0.52, 0.62], 0.18)
  for (const [color, radius] of [
    ['#e0524d', 0.18],
    ['#fbf6ea', 0.12],
    ['#e0524d', 0.055],
  ] as const) {
    context.fillStyle = color
    context.beginPath()
    context.arc(0.5, 0.2, radius, 0, 2 * Math.PI)
    context.fill()
  }

  round(context, sack, 0.5, -0.33, 0.23)
  outlined(context, straw, [0.36, -0.16, 0.28, 0.07], 0.035)
  context.fillStyle = INK
  context.beginPath()
  for (const x of [0.42, 0.58]) context.ellipse(x, -0.36, 0.028, 0.038, 0, 0, 2 * Math.PI)
  context.fill()
  // A mouth that is sewn on
  context.beginPath()
  line(context, 0.41, -0.25, 0.59, -0.25)
  for (const x of [0.45, 0.5, 0.55]) line(context, x, -0.275, x, -0.225)
  context.lineWidth = 0.022
  context.stroke()
}

function prepare(context: CanvasRenderingContext2D) {
  context.lineWidth = 0.035
  context.strokeStyle = INK
  context.lineJoin = 'round'
  context.lineCap = 'round'
}

function round(
  context: CanvasRenderingContext2D,
  fill: string,
  x: number,
  y: number,
  radius: number,
) {
  context.fillStyle = fill
  context.beginPath()
  context.arc(x, y, radius, 0, 2 * Math.PI)
  context.fill()
  context.stroke()
}

/** Draws a padlock that goes from -1 to 1. */
export function drawLock(context: CanvasRenderingContext2D, fill: string, outline?: string) {
  const shackle = new Path2D('M-.5-.1V-.45A.5.5 0 0 1 .5-.45V-.1')
  const body = new Path2D('M-.8-.1H.8V1H-.8Z')
  context.lineJoin = 'round'
  if (outline) {
    context.strokeStyle = outline
    context.lineWidth = 0.6
    context.stroke(shackle)
    context.stroke(body)
  }
  context.strokeStyle = context.fillStyle = fill
  context.lineWidth = 0.25
  context.stroke(shackle)
  context.fill(body)
}

function shadow(context: CanvasRenderingContext2D, y: number, width: number) {
  context.fillStyle = 'rgb(0 0 0 / 0.18)'
  context.beginPath()
  context.ellipse(0.5, y, width, 0.09, 0, 0, 2 * Math.PI)
  context.fill()
}

function plant(context: CanvasRenderingContext2D) {
  shadow(context, 0.9, 0.3)
  context.fillStyle = '#d9774f'
  context.beginPath()
  context.moveTo(0.27, 0.55)
  context.lineTo(0.73, 0.55)
  context.lineTo(0.66, 0.92)
  context.lineTo(0.34, 0.92)
  context.closePath()
  context.fill()
  context.stroke()
  for (const [angle, length, color] of [
    [-1.05, 0.55, '#3f8f5c'],
    [1.05, 0.55, '#3f8f5c'],
    [-0.5, 0.78, '#4da56b'],
    [0.5, 0.78, '#4da56b'],
    [0, 0.9, '#62bb7f'],
  ] as const) {
    context.save()
    context.translate(0.5, 0.58)
    context.rotate(angle)
    context.fillStyle = color
    context.beginPath()
    context.moveTo(0, 0)
    context.quadraticCurveTo(-0.2, -length * 0.55, 0, -length)
    context.quadraticCurveTo(0.2, -length * 0.55, 0, 0)
    context.fill()
    context.stroke()
    context.restore()
  }
}

function outlined(
  context: CanvasRenderingContext2D,
  fill: string,
  box: [number, number, number, number],
  radius: number | number[],
) {
  shape(context, fill, box, radius)
  context.stroke()
}

function chair(
  context: CanvasRenderingContext2D,
  facing: 'v' | '^' | '<' | '>',
  isFront: boolean,
) {
  const [seat, back] = ['#6f9fd8', '#4a78b5']
  if (!isFront) {
    shadow(context, 0.88, 0.32)
    if (facing === 'v') outlined(context, back, [0.2, 0, 0.6, 0.55], 0.12)
    context.beginPath()
    line(context, 0.27, 0.7, 0.27, 0.9)
    line(context, 0.73, 0.7, 0.73, 0.9)
    context.stroke()
    outlined(context, seat, [0.2, 0.38, 0.6, 0.4], 0.1)
  }
  if (facing === '^') outlined(context, back, [0.2, 0.3, 0.6, 0.55], 0.12)
  if (isFront) return
  if (facing === '>') outlined(context, back, [0.15, 0.05, 0.17, 0.72], 0.08)
  if (facing === '<') outlined(context, back, [0.68, 0.05, 0.17, 0.72], 0.08)
}

function sofa(
  context: CanvasRenderingContext2D,
  facing: 'd' | 'u' | 'l' | 'r',
  same: Sides,
  isFront: boolean,
) {
  const [seat, back] = ['#ef9a7f', '#d9705a']
  const isSideways = facing === 'l' || facing === 'r'
  // The arms are at both ends of the whole sofa.
  if (isSideways) {
    const start = same.up ? -0.25 : 0
    const side = facing === 'r' ? 0.02 : 0.68
    if (!isFront) outlined(context, seat, [0.06, start, 0.88, 0.9 - start], 0.08)
    if (!same.down) outlined(context, back, [0.06, 0.62, 0.88, 0.32], 0.1)
    if (isFront) return
    outlined(context, back, [side, start - 0.2, 0.3, (same.down ? 1 : 0.94) - start + 0.2], 0.1)
    return
  }
  const [left, right] = [same.left ? 0 : 0.04, same.right ? 1 : 0.96]
  const round = (radius: number) => [
    same.left ? 0 : radius,
    same.right ? 0 : radius,
    same.right ? 0 : radius,
    same.left ? 0 : radius,
  ]
  const box = (top: number, height: number): [number, number, number, number] => [
    left,
    top,
    right - left,
    height,
  ]
  if (!isFront) {
    if (facing === 'd') outlined(context, back, box(-0.05, 0.6), round(0.14))
    outlined(context, seat, box(0.35, 0.55), round(0.08))
  }
  if (!same.left) outlined(context, back, [0.02, 0.2, 0.2, 0.72], 0.09)
  if (!same.right) outlined(context, back, [0.78, 0.2, 0.2, 0.72], 0.09)
  if (facing === 'u') outlined(context, back, box(0.25, 0.67), round(0.14))
}
