import { flushSync, mount, unmount, type Component } from 'svelte'
import type { Look, PetKind } from './appearance'
import AvatarPicture from './AvatarPicture.svelte'
import { animate, gestures, type Emote, type Gesture } from './emotes'
import { fightGestures, type Animation, type FightPose } from './fighting'
import {
  drawDoor,
  drawDummy,
  drawDummyStand,
  drawFurniture,
  dummyPivot,
  margin,
} from './furniture'
import { character, directions, type Facing } from './map'
import PetPicture from './PetPicture.svelte'
import type { PetMood, PetPose } from './pets'
import { statuses, type PersonStatus } from './status'
import type { DummyPose } from './training'

/** The size of a picture that the rest of the app uses too. */
interface Size {
  width: number
  height: number
  /** How far down the feet are. */
  feet: number
  /** How wide the picture is on the map, in tiles. Nobody fills all of it. */
  tiles: number
}

const avatarSize: Size = { width: 64, height: 88, feet: 83, tiles: 1.25 }
const petSize: Size = { width: 64, height: 64, feet: 59, tiles: 0.85 }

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
  /** What it does in a fight, which hides the emote. */
  fight: Animation | undefined
}

/** The poses that every avatar needs all the time. The last column is for sitting. */
const usualPoses: Pose[][] = views.map((view) => [
  ...strides.map((stride) => ({ view, stride })),
  { view, isSitting: true },
])

/** The poses of a pet, which are the same in every row. It always sleeps the same way. */
const petPoses: { stride?: Stride; mood: PetMood }[] = [
  ...(['awake', 'happy'] as const).flatMap((mood) => strides.map((stride) => ({ stride, mood }))),
  { mood: 'asleep' },
]

/** More than there are people in the lounge, so that nobody on the screen is drawn twice. */
const MOST_PICTURES = 400

/** Emotes and fights take more memory, and nobody needs more than a few at a time. */
const MOST_GESTURES = 200

/** A shield, which marks those who are out of all fights (PVP-2). It is 2 high. */
const SHIELD = 'M0-1L.85-.7V0C.85.5.5.8 0 1C-.5.8-.85.5-.85 0V-.7Z'

/** Nobody says the same thing twice, so most of these are only used once. */
const MOST_BUBBLES = 50

/** The size of the text in a bubble (CHT-2), in tiles, and how much of it there can be. */
const bubble = { font: 0.28, lineHeight: 0.36, width: 4.5, lines: 4 }

const FONT = 'system-ui, sans-serif'

/** What is behind a label. White text is easy to read on it, whatever it is in front of. */
const LABEL = 'rgb(33 28 43 / 0.82)'

/**
 * Pictures that are drawn once and then copied to the map in every frame, which is
 * much faster than drawing them again.
 */
export class Sprites {
  /** In pixels of the screen. */
  readonly tile: number
  #furniture = new Map<string, HTMLCanvasElement>()
  #labels = new Map<string, HTMLCanvasElement>()
  #petLabels = new Map<string, HTMLCanvasElement>()
  #bubbles = new Map<string, HTMLCanvasElement>()
  #cheers = new Map<string, HTMLCanvasElement>()
  /** The usual poses of a look. */
  #avatars = new Map<string, Sheet>()
  /** The gestures of a look for one emote or one pose in a fight, seen from one side. */
  #gestures = new Map<string, Sheet>()
  /** All poses of each kind of pet. */
  #pets = new Map<string, Sheet>()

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

  /** Draws a dummy on a tile, whose top left corner is at `x`, `y`. */
  drawDummy(context: CanvasRenderingContext2D, { lean, height }: DummyPose, x: number, y: number) {
    const [left, top] = [-margin.side * this.tile, -margin.top * this.tile]
    const stand = this.#tilePicture('dummy stand', drawDummyStand)
    context.drawImage(stand, Math.round(x + left), Math.round(y + top))
    const [pivotX, pivotY] = [dummyPivot.x * this.tile, dummyPivot.y * this.tile]
    context.save()
    context.translate(x + pivotX, y + pivotY)
    context.scale(1, height)
    context.rotate(lean)
    context.drawImage(this.#tilePicture('dummy', drawDummy), left - pivotX, top - pivotY)
    context.restore()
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
    { facing, stride, isSitting, emote, emoteMs, fight }: Action,
    x: number,
    y: number,
    breath: number,
  ) {
    const view = viewOf(facing)
    const scale = this.#scale(avatarSize)
    const key = [look.skin, look.hair, look.hair_color, look.outfit, look.outfit_color].join()
    const drawSheet = (poses: Pose[][]) => {
      const all = poses.map((row) => row.map((pose) => ({ look, ...pose })))
      return this.#drawSheet(AvatarPicture, avatarSize, all)
    }
    let { sheet } = remember(this.#avatars, key, () => drawSheet(usualPoses))
    let row = views.indexOf(view)
    let column = isSitting ? strides.length : strides.indexOf(stride)
    let [hop, lean, stretch] = [0, 0, breath]
    /** The pictures of an emote or a fight, once they are drawn. */
    const gestureSheet = (name: Emote | FightPose, all: readonly Gesture[]) => {
      const draw = () => {
        const poses = all.map((gesture): Pose => ({ view, isSitting, gesture }))
        return drawSheet([poses])
      }
      return remember(this.#gestures, [key, name, view, isSitting].join(), draw, MOST_GESTURES).sheet
    }

    if (fight) {
      const { pose, gesture, forward, back, down } = fight
      const drawn = gestureSheet(pose, fightGestures(pose))
      if (drawn) {
        ;[sheet, row, column] = [drawn, 0, gesture]
        if (!isSitting) drawShadow(context, x, y, scale, 1 + down)
      }
      // All of this also moves the usual picture, or nobody would see the first attack.
      const { x: aheadX, y: aheadY } = directions[facing]
      const leap = this.tile * (isSitting ? 0.1 : 0.3) * forward
      x += aheadX * leap
      y += aheadY * leap
      // Away from where the avatar looks
      const side = facing === 'left' ? 1 : -1
      lean = side * (0.22 * back + (isSitting ? 0.35 : Math.PI / 2) * down)
      if (!isSitting) {
        // The middle of the avatar ends up where its feet were.
        x -= side * this.tile * 0.7 * down
        y -= this.tile * 0.15 * down
      }
    } else if (emote) {
      const drawn = gestureSheet(emote, gestures(emote))
      if (drawn) {
        const now = animate(emote, emoteMs)
        ;[sheet, row, column] = [drawn, 0, now.gesture]
        ;[hop, lean, stretch] = [now.hop * this.tile, now.lean, now.stretch]
        // Nobody jumps off a chair.
        if (isSitting) hop /= 3
        else drawShadow(context, x, y, scale)
      }
    }
    if (!sheet) return

    context.save()
    context.translate(x, y - hop)
    context.rotate(lean)
    this.#drawPose(context, sheet, avatarSize, [row, column], facing, stretch)
    context.restore()
  }

  /** Draws a pet whose feet are at `x`, `y`. The first time, it takes a moment too. */
  drawPet(context: CanvasRenderingContext2D, kind: PetKind, pose: PetPose, x: number, y: number) {
    const { facing, stride, mood, hop, lean, stretch, size } = pose
    const draw = () => {
      const row = (view: View) =>
        petPoses.map((pose) => ({ kind, view, hasShadow: false, ...pose }))
      return this.#drawSheet(PetPicture, petSize, views.map(row))
    }
    const { sheet } = remember(this.#pets, kind, draw)
    if (!sheet || !size) return

    const isAsleep = mood === 'asleep'
    drawShadow(context, x, y, this.#scale(petSize) * size, isAsleep ? 1.4 : 1)
    const column = petPoses.findIndex((one) => {
      return one.mood === mood && (isAsleep || one.stride === stride)
    })
    context.save()
    context.translate(x, y - hop * this.tile)
    context.rotate(lean)
    context.scale(size, size)
    const row = views.indexOf(viewOf(facing))
    this.#drawPose(context, sheet, petSize, [row, column], facing, stretch)
    context.restore()
  }

  /** Draws one picture of a sheet with the feet at 0, 0. */
  #drawPose(
    context: CanvasRenderingContext2D,
    sheet: HTMLCanvasElement,
    size: Size,
    [row, column]: readonly [number, number],
    facing: Facing,
    stretch: number,
  ) {
    const [width, height] = this.#pixels(size)
    const drawnHeight = height * stretch
    if (facing === 'left') context.scale(-1, 1)
    context.drawImage(
      sheet,
      column * width,
      row * height,
      width,
      height,
      -width / 2,
      -drawnHeight * (size.feet / size.height),
      width,
      drawnHeight,
    )
  }

  /** The pixels for each unit of a picture. */
  #scale({ tiles, width }: Size) {
    return (this.tile * tiles) / width
  }

  /** The width and the height of a picture on the map. */
  #pixels(size: Size) {
    const scale = this.#scale(size)
    return [Math.round(scale * size.width), Math.round(scale * size.height)] as const
  }

  /** Begins to turn pictures that the rest of the app uses into one bitmap. */
  #drawSheet<Props extends Record<string, any>>(
    Picture: Component<Props>,
    size: Size,
    all: Props[][],
  ): Sheet {
    const columns = all[0]!.length
    const [oneWidth, oneHeight] = this.#pixels(size)
    const [width, height] = [oneWidth * columns, oneHeight * all.length]
    const together = document.createElementNS('http://www.w3.org/2000/svg', 'svg')
    // Firefox draws nothing without a size.
    setAttributes(together, { width, height })
    together.setAttribute('viewBox', `0 0 ${size.width * columns} ${size.height * all.length}`)
    for (const [row, inRow] of all.entries()) {
      for (const [column, props] of inRow.entries()) {
        const target = document.createElement('div')
        const component = mount(Picture, { target, props })
        flushSync()
        const svg = target.querySelector('svg')!.cloneNode(true) as SVGElement
        unmount(component)
        setAttributes(svg, {
          x: column * size.width,
          y: row * size.height,
          width: size.width,
          height: size.height,
        })
        together.append(svg)
      }
    }

    const image = new Image()
    const text = new XMLSerializer().serializeToString(together)
    image.src = `data:image/svg+xml,${encodeURIComponent(text)}`
    const drawn: Sheet = {}
    image.decode().then(() => {
      const [canvas, context] = picture(width, height)
      context.drawImage(image, 0, 0, width, height)
      drawn.sheet = canvas
    })
    return drawn
  }

  /** What shows above an avatar (MAP-5), with a shield for those who are protected. */
  label(
    username: string,
    level: number,
    status: PersonStatus,
    isProtected: boolean,
  ): HTMLCanvasElement {
    return remember(this.#labels, [username, level, status, isProtected].join(), () => {
      const size = this.tile * 0.26
      const nameFont = `600 ${size}px ${FONT}`
      const smallFont = `${size * 0.85}px ${FONT}`
      const small = `${statuses[status].label} · Level ${level}`

      const [, measure] = picture(1, 1)
      measure.font = nameFont
      const shieldWidth = isProtected ? size * 1.05 : 0
      const nameWidth = measure.measureText(username).width + shieldWidth
      measure.font = smallFont
      const smallWidth = measure.measureText(small).width + size * 1.05
      const width = Math.max(nameWidth, smallWidth) + size * 1.2
      const height = size * 2.75

      const [canvas, context] = picture(width, height)
      context.fillStyle = LABEL
      context.beginPath()
      context.roundRect(0, 0, width, height, size * 0.6)
      context.fill()
      context.textBaseline = 'middle'
      context.fillStyle = '#fff'
      context.font = nameFont
      const nameStart = (width - nameWidth) / 2
      context.fillText(username, nameStart + shieldWidth, size * 0.88)
      if (isProtected) {
        drawIcon(context, SHIELD, '#8fd0ff', nameStart + size * 0.38, size * 0.86, size * 0.45)
      }
      const start = (width - smallWidth) / 2
      const { icon, color } = statuses[status]
      drawIcon(context, icon, color, start + size * 0.38, size * 1.92, size * 0.38)
      context.fillStyle = '#e6e2ee'
      context.font = smallFont
      context.fillText(small, start + size * 1.05, size * 1.95)
      return canvas
    })
  }

  /** What shows above a pet that someone points at (PET-3). */
  petLabel(name: string): HTMLCanvasElement {
    return remember(this.#petLabels, name, () => {
      const size = this.tile * 0.26
      const font = `600 ${size}px ${FONT}`
      const [, measure] = picture(1, 1)
      measure.font = font
      const [width, height] = [measure.measureText(name).width + size * 1.2, size * 1.7]
      const [canvas, context] = picture(width, height)
      // The name of the owner can be behind it.
      context.fillStyle = 'rgb(33 28 43)'
      context.beginPath()
      context.roundRect(0, 0, width, height, size * 0.6)
      context.fill()
      context.fillStyle = '#fff'
      context.font = font
      context.textAlign = 'center'
      context.textBaseline = 'middle'
      context.fillText(name, width / 2, height * 0.53)
      return canvas
    }, MOST_BUBBLES)
  }

  /** A few words that show above an avatar for a moment, such as `+10 EXP`. */
  cheer(text: string, scale = 1): HTMLCanvasElement {
    const make = () => {
      const size = this.tile * 0.3 * scale
      const font = `800 ${size}px ${FONT}`
      const [, measure] = picture(1, 1)
      measure.font = font
      const [canvas, context] = picture(measure.measureText(text).width + size * 0.5, size * 1.5)
      const [x, y] = [canvas.width / 2, canvas.height / 2]
      context.font = font
      context.textAlign = 'center'
      context.textBaseline = 'middle'
      context.lineJoin = 'round'
      // Easy to read on every floor
      context.lineWidth = size * 0.3
      context.strokeStyle = '#211c2b'
      context.strokeText(text, x, y)
      context.fillStyle = '#ffd65c'
      context.fillText(text, x, y)
      return canvas
    }
    return remember(this.#cheers, [text, scale].join(), make, MOST_BUBBLES)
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

function viewOf(facing: Facing): View {
  return facing === 'up' ? 'back' : facing === 'down' ? 'front' : 'side'
}

/** Many pictures of an avatar or a pet in one, or nothing while they are still being drawn. */
interface Sheet {
  sheet?: HTMLCanvasElement
}

/**
 * Stays on the floor while an avatar or a pet jumps, and gets wider while an avatar falls over.
 * `AvatarPicture` and `PetPicture` have about the same one.
 */
function drawShadow(
  context: CanvasRenderingContext2D,
  x: number,
  y: number,
  scale: number,
  width = 1,
) {
  context.fillStyle = 'rgb(0 0 0 / 0.18)'
  context.beginPath()
  context.ellipse(x, y, 17 * scale * width, 4 * scale, 0, 0, 2 * Math.PI)
  context.fill()
}

/** Draws how much health someone has left, from 0 to 1, with its upper edge in the middle at `x`, `y`. */
export function drawHealth(
  context: CanvasRenderingContext2D,
  x: number,
  y: number,
  [width, height]: readonly [number, number],
  health: number,
) {
  const border = height / 5
  context.fillStyle = LABEL
  context.beginPath()
  context.roundRect(x - width / 2, y, width, height, height / 2)
  context.fill()
  if (!health) return
  const [left, inside] = [x - width / 2 + border, height - 2 * border]
  context.fillStyle = health > 0.5 ? '#5fd08a' : health > 0.25 ? '#f5b04c' : '#ff7d74'
  context.beginPath()
  const filled = Math.max((width - 2 * border) * health, inside)
  context.roundRect(left, y + border, filled, inside, inside / 2)
  context.fill()
}

/** Draws an icon that is about 2 high around its middle. */
function drawIcon(
  context: CanvasRenderingContext2D,
  icon: string,
  color: string,
  x: number,
  y: number,
  radius: number,
) {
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
