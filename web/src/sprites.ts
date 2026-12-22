import { flushSync, mount, unmount } from 'svelte'
import type { Look } from './appearance'
import AvatarPicture from './AvatarPicture.svelte'
import { drawFurniture, margin } from './furniture'
import type { PersonStatus } from './live.svelte'
import { character, type Facing } from './map'

/** The size of `AvatarPicture`, and how far down the feet are. */
const AVATAR_WIDTH = 64
const AVATAR_HEIGHT = 88
const AVATAR_FEET = 83

/** How wide this picture is on the map, in tiles. The avatar does not fill all of it. */
const AVATAR_TILES = 1.25

const views = ['front', 'back', 'side'] as const
const strides = [0, 1, -1] as const
export type Stride = (typeof strides)[number]

/** More than there are people in the lounge, so that nobody on the screen is drawn twice. */
const MOST_PICTURES = 400

const FONT = 'system-ui, sans-serif'

const statuses: Record<PersonStatus, string> = {
  available: 'Available',
  in_meeting: 'In a meeting',
}

/**
 * Pictures that are drawn once and then copied to the map in every frame, which is
 * much faster than drawing them again.
 */
export class Sprites {
  /** In pixels of the screen. */
  readonly tile: number
  #furniture = new Map<string, HTMLCanvasElement>()
  #labels = new Map<string, HTMLCanvasElement>()
  /** Every view and pose of a look, or nothing while they are still being drawn. */
  #avatars = new Map<string, { sheet?: HTMLCanvasElement }>()

  constructor(tile: number) {
    this.tile = tile
  }

  /** What stands on a tile of the map. */
  furniture(x: number, y: number): HTMLCanvasElement {
    // Pieces look different depending on where they go on.
    const around = [character(x, y - 1), character(x, y + 1), character(x - 1, y), character(x + 1, y)]
    const kind = character(x, y)
    const variety = kind === 'b' ? x % 7 : ''
    const key = kind + around.map((other) => Number(other === kind)).join('') + variety
    return remember(this.#furniture, key, () => {
      const width = 1 + 2 * margin.side
      const height = margin.top + 1 + margin.bottom
      const [canvas, context] = picture(width * this.tile, height * this.tile)
      context.scale(this.tile, this.tile)
      context.translate(margin.side, margin.top)
      drawFurniture(context, x, y)
      return canvas
    })
  }

  /**
   * Draws an avatar whose feet are at `x`, `y`. `breath` stretches it a little. The
   * first time that a look appears, it takes a moment until there is something to
   * see.
   */
  drawAvatar(
    context: CanvasRenderingContext2D,
    look: Look,
    facing: Facing,
    stride: Stride,
    x: number,
    y: number,
    breath: number,
  ) {
    const key = [look.skin, look.hair, look.hair_color, look.outfit, look.outfit_color].join()
    const { sheet } = remember(this.#avatars, key, () => {
      const avatar: { sheet?: HTMLCanvasElement } = {}
      this.#drawSheet(look).then((sheet) => (avatar.sheet = sheet))
      return avatar
    })
    if (!sheet) return

    const view = facing === 'up' ? 'back' : facing === 'down' ? 'front' : 'side'
    const width = sheet.width / strides.length
    const height = sheet.height / views.length
    const drawnHeight = height * breath
    context.save()
    context.translate(x, y - drawnHeight * (AVATAR_FEET / AVATAR_HEIGHT))
    if (facing === 'left') context.scale(-1, 1)
    context.drawImage(
      sheet,
      strides.indexOf(stride) * width,
      views.indexOf(view) * height,
      width,
      height,
      -width / 2,
      0,
      width,
      drawnHeight,
    )
    context.restore()
  }

  /** Turns the pictures that the rest of the app uses into one bitmap. */
  async #drawSheet(look: Look) {
    const scale = (this.tile * AVATAR_TILES) / AVATAR_WIDTH
    const width = Math.round(scale * AVATAR_WIDTH) * strides.length
    const height = Math.round(scale * AVATAR_HEIGHT) * views.length
    const all = document.createElementNS('http://www.w3.org/2000/svg', 'svg')
    // Firefox draws nothing without a size.
    setAttributes(all, { width, height })
    all.setAttribute(
      'viewBox',
      `0 0 ${AVATAR_WIDTH * strides.length} ${AVATAR_HEIGHT * views.length}`,
    )
    for (const [row, view] of views.entries()) {
      for (const [column, stride] of strides.entries()) {
        const target = document.createElement('div')
        const component = mount(AvatarPicture, { target, props: { look, view, stride } })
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
    await image.decode()
    const [canvas, context] = picture(width, height)
    context.drawImage(image, 0, 0, width, height)
    return canvas
  }

  /** What shows above an avatar (MAP-5). */
  label(username: string, level: number, status: PersonStatus): HTMLCanvasElement {
    return remember(this.#labels, [username, level, status].join(), () => {
      const size = this.tile * 0.26
      const nameFont = `600 ${size}px ${FONT}`
      const smallFont = `${size * 0.85}px ${FONT}`
      const small = `${statuses[status]} · Level ${level}`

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
}

/** The icons have different shapes too, because color is never the only signal. */
function drawStatus(
  context: CanvasRenderingContext2D,
  status: PersonStatus,
  x: number,
  y: number,
  radius: number,
) {
  context.beginPath()
  if (status === 'available') {
    context.fillStyle = '#5fd08a'
    context.arc(x, y, radius, 0, 2 * Math.PI)
    context.fill()
    return
  }
  // A speech bubble
  context.fillStyle = '#f5b04c'
  context.roundRect(x - radius, y - radius, 2 * radius, 1.5 * radius, radius * 0.4)
  context.moveTo(x - radius * 0.5, y + radius * 0.4)
  context.lineTo(x - radius * 0.5, y + radius * 1.1)
  context.lineTo(x + radius * 0.3, y + radius * 0.4)
  context.fill()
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
): Value {
  const value = all.get(key) ?? make()
  // The latest one is always at the end.
  all.delete(key)
  all.set(key, value)
  if (all.size > MOST_PICTURES) all.delete(all.keys().next().value!)
  return value
}
