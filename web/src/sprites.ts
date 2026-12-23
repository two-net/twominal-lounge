import { flushSync, mount, unmount } from 'svelte'
import type { Look } from './appearance'
import AvatarPicture from './AvatarPicture.svelte'
import { animate, gestures, type Emote, type Gesture } from './emotes'
import { drawDoor, drawFurniture, margin } from './furniture'
import { character, type Facing } from './map'
import { statuses, type PersonStatus } from './status'

/** The size of `AvatarPicture`, and how far down the feet are. */
const AVATAR_WIDTH = 64
const AVATAR_HEIGHT = 88
const AVATAR_FEET = 83

/** How wide this picture is on the map, in tiles. The avatar does not fill all of it. */
const AVATAR_TILES = 1.25

const views = ['front', 'back', 'side'] as const
type View = (typeof views)[number]
const strides = [0, 1, -1] as const
export type Stride = (typeof strides)[number]

/** One picture of an avatar. */
interface Pose {
  view: View
  stride?: Stride
  isSitting?: boolean
  gesture?: Gesture
}

/** What an avatar does. */
export interface Action {
  facing: Facing
  stride: Stride
  isSitting: boolean
  emote: Emote | undefined
  /** How long it has been playing the emote. */
  emoteMs: number
}

/** The poses that every avatar needs all the time. The last column is for sitting. */
const usualPoses: Pose[][] = views.map((view) => [
  ...strides.map((stride) => ({ view, stride })),
  { view, isSitting: true },
])

/** More than there are people in the lounge, so that nobody on the screen is drawn twice. */
const MOST_PICTURES = 400

/** Emotes take more memory, and nobody plays more than one at a time. */
const MOST_EMOTES = 200

/** Nobody says the same thing twice, so most of these are only used once. */
const MOST_BUBBLES = 50

/** The size of the text in a bubble (CHT-2), in tiles, and how much of it there can be. */
const bubble = { font: 0.28, lineHeight: 0.36, width: 4.5, lines: 4 }

const FONT = 'system-ui, sans-serif'

/**
 * Pictures that are drawn once and then copied to the map in every frame, which is
 * much faster than drawing them again.
 */
export class Sprites {
  /** In pixels of the screen. */
  readonly tile: number
  #furniture = new Map<string, HTMLCanvasElement>()
  #labels = new Map<string, HTMLCanvasElement>()
  #bubbles = new Map<string, HTMLCanvasElement>()
  /** The usual poses of a look. */
  #avatars = new Map<string, Sheet>()
  /** The gestures of a look for one emote, seen from one side. */
  #emotes = new Map<string, Sheet>()

  constructor(tile: number) {
    this.tile = tile
  }

  /**
   * What stands on a tile of the map, or only the part that is in front of the person
   * on it.
   */
  furniture(x: number, y: number, isFront = false): HTMLCanvasElement {
    // Pieces look different depending on where they go on.
    const around = [character(x, y - 1), character(x, y + 1), character(x - 1, y), character(x + 1, y)]
    const kind = character(x, y)
    const variety = kind === 'b' ? x % 7 : ''
    const same = around.map((other) => Number(other === kind)).join('')
    const key = [kind, same, variety, isFront].join()
    return this.#tilePicture(key, (context) => drawFurniture(context, x, y, isFront))
  }

  /** The closed door of a meeting room, which goes on the lower one of its two tiles. */
  door(): HTMLCanvasElement {
    return this.#tilePicture('door', drawDoor)
  }

  /** Draws something on a tile, with the margin around it. */
  #tilePicture(key: string, draw: (context: CanvasRenderingContext2D) => void) {
    return remember(this.#furniture, key, () => {
      const width = 1 + 2 * margin.side
      const height = margin.top + 1 + margin.bottom
      const [canvas, context] = picture(width * this.tile, height * this.tile)
      context.scale(this.tile, this.tile)
      context.translate(margin.side, margin.top)
      draw(context)
      return canvas
    })
  }

  /**
   * Draws an avatar whose feet are at `x`, `y`. `breath` stretches it a little. The
   * first time that a look appears, it takes a moment until there is something to
   * see. The first time that it plays an emote, it stays still for that moment.
   */
  drawAvatar(
    context: CanvasRenderingContext2D,
    look: Look,
    { facing, stride, isSitting, emote, emoteMs }: Action,
    x: number,
    y: number,
    breath: number,
  ) {
    const view = facing === 'up' ? 'back' : facing === 'down' ? 'front' : 'side'
    const key = [look.skin, look.hair, look.hair_color, look.outfit, look.outfit_color].join()
    let { sheet } = remember(this.#avatars, key, () => this.#drawSheet(look, usualPoses))
    let row = views.indexOf(view)
    let column = isSitting ? strides.length : strides.indexOf(stride)
    let [hop, lean, stretch] = [0, 0, breath]

    if (emote) {
      const emoteKey = [key, emote, view, isSitting].join()
      const drawEmote = () => {
        const poses = gestures(emote).map((gesture): Pose => ({ view, isSitting, gesture }))
        return this.#drawSheet(look, [poses])
      }
      const drawn = remember(this.#emotes, emoteKey, drawEmote, MOST_EMOTES)
      if (drawn.sheet) {
        const now = animate(emote, emoteMs)
        ;[sheet, row, column] = [drawn.sheet, 0, now.gesture]
        ;[hop, lean, stretch] = [now.hop * this.tile, now.lean, now.stretch]
        // Nobody jumps off a chair.
        if (isSitting) hop /= 3
        else drawShadow(context, x, y, this.#avatarScale)
      }
    }
    if (!sheet) return

    const width = Math.round(this.#avatarScale * AVATAR_WIDTH)
    const height = Math.round(this.#avatarScale * AVATAR_HEIGHT)
    const drawnHeight = height * stretch
    context.save()
    context.translate(x, y - hop)
    context.rotate(lean)
    if (facing === 'left') context.scale(-1, 1)
    context.drawImage(
      sheet,
      column * width,
      row * height,
      width,
      height,
      -width / 2,
      -drawnHeight * (AVATAR_FEET / AVATAR_HEIGHT),
      width,
      drawnHeight,
    )
    context.restore()
  }

  /** The pixels for each unit of `AvatarPicture`. */
  get #avatarScale() {
    return (this.tile * AVATAR_TILES) / AVATAR_WIDTH
  }

  /** Begins to turn the pictures that the rest of the app uses into one bitmap. */
  #drawSheet(look: Look, poses: Pose[][]): Sheet {
    const columns = poses[0]!.length
    const width = Math.round(this.#avatarScale * AVATAR_WIDTH) * columns
    const height = Math.round(this.#avatarScale * AVATAR_HEIGHT) * poses.length
    const all = document.createElementNS('http://www.w3.org/2000/svg', 'svg')
    // Firefox draws nothing without a size.
    setAttributes(all, { width, height })
    all.setAttribute(
      'viewBox',
      `0 0 ${AVATAR_WIDTH * columns} ${AVATAR_HEIGHT * poses.length}`,
    )
    for (const [row, inRow] of poses.entries()) {
      for (const [column, pose] of inRow.entries()) {
        const target = document.createElement('div')
        const component = mount(AvatarPicture, { target, props: { look, ...pose } })
        flushSync()
        const svg = target.querySelector('svg')!.cloneNode(true) as SVGElement
        unmount(component)
        setAttributes(svg, {
          x: column * AVATAR_WIDTH,
          y: row * AVATAR_HEIGHT,
          width: AVATAR_WIDTH,
          height: AVATAR_HEIGHT,
        })
        all.append(svg)
      }
    }

    const image = new Image()
    image.src = `data:image/svg+xml,${encodeURIComponent(new XMLSerializer().serializeToString(all))}`
    const drawn: Sheet = {}
    image.decode().then(() => {
      const [canvas, context] = picture(width, height)
      context.drawImage(image, 0, 0, width, height)
      drawn.sheet = canvas
    })
    return drawn
  }

  /** What shows above an avatar (MAP-5). */
  label(username: string, level: number, status: PersonStatus): HTMLCanvasElement {
    return remember(this.#labels, [username, level, status].join(), () => {
      const size = this.tile * 0.26
      const nameFont = `600 ${size}px ${FONT}`
      const smallFont = `${size * 0.85}px ${FONT}`
      const small = `${statuses[status].label} · Level ${level}`

      const [, measure] = picture(1, 1)
      measure.font = nameFont
      const nameWidth = measure.measureText(username).width
      measure.font = smallFont
      const smallWidth = measure.measureText(small).width + size * 1.05
      const width = Math.max(nameWidth, smallWidth) + size * 1.2
      const height = size * 2.75

      const [canvas, context] = picture(width, height)
      context.fillStyle = 'rgb(33 28 43 / 0.82)'
      context.beginPath()
      context.roundRect(0, 0, width, height, size * 0.6)
      context.fill()
      context.textBaseline = 'middle'
      context.fillStyle = '#fff'
      context.font = nameFont
      context.fillText(username, (width - nameWidth) / 2, size * 0.88)
      const start = (width - smallWidth) / 2
      drawStatus(context, status, start + size * 0.38, size * 1.92, size * 0.38)
      context.fillStyle = '#e6e2ee'
      context.font = smallFont
      context.fillText(small, start + size * 1.05, size * 1.95)
      return canvas
    })
  }

  /** A speech bubble, whose lower end points at whoever says this (CHT-2). */
  bubble(text: string): HTMLCanvasElement {
    const make = () => {
      const [size, lineHeight] = [this.tile * bubble.font, this.tile * bubble.lineHeight]
      const font = `${size}px ${FONT}`
      const [, measure] = picture(1, 1)
      measure.font = font
      const widthOf = (line: string) => measure.measureText(line).width
      const lines = wrap(text, bubble.lines, (line) => widthOf(line) > this.tile * bubble.width)

      const [padding, tail] = [size * 0.6, size * 0.5]
      const width = Math.max(...lines.map(widthOf), size) + 2 * padding
      const height = lines.length * lineHeight + 1.4 * padding
      const [canvas, context] = picture(width, height + tail)
      context.fillStyle = '#fff'
      context.beginPath()
      context.roundRect(0, 0, width, height, size * 0.7)
      context.moveTo(width / 2 - tail, height)
      context.lineTo(width / 2, height + tail)
      context.lineTo(width / 2 + tail, height)
      context.fill()
      context.fillStyle = '#211c2b'
      context.font = font
      context.textAlign = 'center'
      context.textBaseline = 'middle'
      for (const [index, line] of lines.entries()) {
        context.fillText(line, width / 2, 0.7 * padding + (index + 0.5) * lineHeight)
      }
      return canvas
    }
    return remember(this.#bubbles, text, make, MOST_BUBBLES)
  }
}

/** Breaks text into lines that are not too wide. If there are too many, it ends with a “…”. */
function wrap(text: string, most: number, isTooWide: (line: string) => boolean): string[] {
  const lines: string[] = []
  for (const paragraph of text.split('\n')) {
    let line = ''
    // Every word, with the space before it
    for (const word of paragraph.match(/\s*\S+/g) ?? []) {
      if (!isTooWide(line + word)) {
        line += word
        continue
      }
      if (line) lines.push(line)
      line = ''
      for (const letter of letters(word.trim())) {
        if (line && isTooWide(line + letter)) {
          lines.push(line)
          line = ''
        }
        line += letter
      }
      if (lines.length > most) break
    }
    if (line) lines.push(line)
    if (lines.length > most) break
  }
  if (lines.length <= most) return lines
  let last = letters(lines[most - 1]!)
  while (last.length && isTooWide(`${last.join('')}…`)) last = last.slice(0, -1)
  return [...lines.slice(0, most - 1), `${last.join('').trimEnd()}…`]
}

const segmenter = new Intl.Segmenter()

/** What people call letters. An emoji can consist of many characters. */
function letters(text: string): string[] {
  return [...segmenter.segment(text)].map(({ segment }) => segment)
}

/** Many pictures of an avatar in one, or nothing while they are still being drawn. */
interface Sheet {
  sheet?: HTMLCanvasElement
}

/** Stays on the floor while the avatar jumps. `AvatarPicture` has the same one. */
function drawShadow(context: CanvasRenderingContext2D, x: number, y: number, scale: number) {
  context.fillStyle = 'rgb(0 0 0 / 0.18)'
  context.beginPath()
  context.ellipse(x, y, 17 * scale, 4 * scale, 0, 0, 2 * Math.PI)
  context.fill()
}

function drawStatus(
  context: CanvasRenderingContext2D,
  status: PersonStatus,
  x: number,
  y: number,
  radius: number,
) {
  const { color, icon } = statuses[status]
  context.save()
  context.translate(x, y)
  context.scale(radius, radius)
  context.fillStyle = color
  context.fill(new Path2D(icon))
  context.restore()
}

function picture(width: number, height: number): [HTMLCanvasElement, CanvasRenderingContext2D] {
  const canvas = document.createElement('canvas')
  canvas.width = Math.ceil(width)
  canvas.height = Math.ceil(height)
  return [canvas, canvas.getContext('2d')!]
}

function setAttributes(element: SVGElement, attributes: Record<string, number>) {
  for (const [name, value] of Object.entries(attributes)) element.setAttribute(name, String(value))
}

/** Makes something once. Forgets what has not been used for the longest time. */
function remember<Value extends object>(
  all: Map<string, Value>,
  key: string,
  make: () => Value,
  most = MOST_PICTURES,
): Value {
  const value = all.get(key) ?? make()
  // The latest one is always at the end.
  all.delete(key)
  all.set(key, value)
  if (all.size > most) all.delete(all.keys().next().value!)
  return value
}
