import type { Tile } from './map'
import { appMotion, Pace } from './motion.svelte'

/** How far the user has come. See `src/level.rs`. */
export interface Progress {
  level: number
  total_exp: number
  /** EXP since they have reached this level. */
  exp: number
  /** How much of that the next level takes. There is none after the highest one. */
  needed: number | null
}

/** How a dummy is doing at the moment when the service sends it. See `src/training.rs`. */
export interface DummyState extends Tile {
  /** From 0 to 1, which is full. At 0, it is beaten. */
  health: number
  /** Until it comes back, if it is beaten. */
  returns_in_ms: number
}

/** How long a dummy takes for each thing that it does (ANI-1). */
const durations = {
  hit: 420,
  /** It stays down after that. */
  fall: 320,
  return: 450,
}

/** How high a dummy that is down still looks, where 1 is upright. */
const DOWN = 0.32

/** How a dummy looks right now. Its stand never moves. */
export interface DummyPose {
  /** How far it leans to the right, in radians. */
  lean: number
  /** How high it looks. This gets less while it tips over backwards. */
  height: number
}

/** A practice target in the training room (TRN-1). This changes with every frame. */
export class Dummy {
  readonly tile: Tile
  #health = 1
  #returnsAt = 0
  /** What it does right now, and for how long it has been doing that. */
  #move: keyof typeof durations | undefined
  #moveMs = 0
  /** Whether it has been seen going down, and not coming back yet. */
  #isDown = false
  /** Where a hit pushes it: -1 is to the left. */
  #side = 1
  #pace = new Pace<'hit' | 'fall'>()

  constructor(tile: Tile) {
    this.tile = tile
  }

  /** Goes on from what the service says, without showing how it came to that. */
  receive(state: Pick<DummyState, 'health' | 'returns_in_ms'>) {
    this.#note(state)
    this.#move = undefined
    this.#isDown = this.isBeaten
  }

  /** Shows a hit by someone at `x`. */
  takeHit(state: DummyState, x: number) {
    this.#note(state)
    // It goes down even if it is back at once.
    if (!state.health) return this.#fall()
    // Many people can hit it at once, and it would shake if each of them began this again (ANI-6).
    if (!this.#pace.allows('hit')) return
    this.#side = Math.sign(this.tile.x - x) || -this.#side
    this.#isDown = false
    this.#begin('hit')
  }

  /** From 0 to 1, which is full. */
  get health(): number {
    // The service only speaks up after a hit.
    return this.#health || (performance.now() < this.#returnsAt ? 0 : 1)
  }

  get isBeaten(): boolean {
    return !this.health
  }

  /** Lets time pass. */
  advance(ms: number) {
    this.#pace.advance(ms)
    this.#moveMs += ms
    if (this.#move && this.#moveMs >= durations[this.#move]) this.#move = undefined
    // It may have been too soon for that before.
    if (this.isBeaten && !this.#isDown) this.#fall()
    if (this.#isDown && !this.isBeaten && !this.#move) {
      this.#isDown = false
      this.#begin('return')
    }
  }

  pose(now: number): DummyPose {
    const part = this.#move ? this.#moveMs / durations[this.#move] : 0
    switch (this.#move) {
      case 'hit': {
        // Back and forth, and less each time
        const push = 0.4 * (1 - part) ** 2 * Math.sin(3 * Math.PI * part)
        return { lean: this.#side * push, height: 1 }
      }
      case 'fall':
        // Slowly at first, as everything falls
        return { lean: this.#side * 0.12 * part, height: 1 - (1 - DOWN) * part * part }
      case 'return': {
        // A bit too far, and then back to where it belongs
        const left = (1 - part) ** 2 * Math.cos(1.5 * Math.PI * part)
        return { lean: 0, height: 1 - (1 - DOWN) * left }
      }
    }
    if (this.#isDown) return { lean: this.#side * 0.12, height: DOWN }
    // All of them sway, but not together.
    const phase = this.tile.x + 2 * this.tile.y
    return { lean: appMotion.isReduced ? 0 : 0.035 * Math.sin(now / 520 + phase), height: 1 }
  }

  #note({ health, returns_in_ms }: Pick<DummyState, 'health' | 'returns_in_ms'>) {
    this.#health = health
    this.#returnsAt = performance.now() + returns_in_ms
  }

  #fall() {
    if (!this.#pace.allows('fall')) return
    this.#isDown = true
    this.#begin('fall')
  }

  #begin(move: keyof typeof durations) {
    this.#move = move
    this.#moveMs = 0
  }
}

/** Something that shows for a while above an avatar or around it. */
export class Moment<Value> {
  #value: Value | undefined
  #ms = 0
  readonly #duration: number

  constructor(duration: number) {
    this.#duration = duration
  }

  begin(value: Value) {
    this.#value = value
    this.#ms = 0
  }

  /** Lets time pass. */
  advance(ms: number) {
    this.#ms += ms
    if (this.#ms >= this.#duration) this.#value = undefined
  }

  /** What it is about, and how much of it is over, from 0 to 1. */
  get now(): { value: Value; part: number } | undefined {
    if (this.#value === undefined) return
    return { value: this.#value, part: this.#ms / this.#duration }
  }
}

/** How long a new level is celebrated (TRN-7), and how long new EXP shows. */
export const LEVEL_UP_MS = 2400
export const GAIN_MS = 1400

/** How visible something is that comes quickly and leaves slowly, once and without flashing. */
export function fade(part: number): number {
  return Math.min(part / 0.12, 1, (1 - part) / 0.35)
}

/** How far something has risen, from 0 to 1. It stays where it is if nothing should move. */
export function rise(part: number): number {
  return appMotion.isReduced ? 0 : 1 - (1 - part) ** 2
}

const SPARKS = 10

/** Draws the light around an avatar with a new level, whose feet are at `x`, `y`. */
export function drawLevelUp(
  context: CanvasRenderingContext2D,
  x: number,
  y: number,
  tile: number,
  part: number,
) {
  context.save()
  const alpha = fade(part)

  const top = y - 1.9 * tile
  const light = context.createLinearGradient(0, y, 0, top)
  light.addColorStop(0, 'rgb(255 214 92 / 0.65)')
  light.addColorStop(1, 'rgb(255 214 92 / 0)')
  context.globalAlpha = alpha
  context.fillStyle = light
  context.beginPath()
  context.moveTo(x - 0.5 * tile, y)
  context.lineTo(x - 0.62 * tile, top)
  context.lineTo(x + 0.62 * tile, top)
  context.lineTo(x + 0.5 * tile, y)
  context.ellipse(x, y, 0.5 * tile, 0.16 * tile, 0, 0, Math.PI)
  context.fill()

  const radius = (0.55 + 0.45 * rise(part)) * tile
  context.strokeStyle = '#ffd65c'
  context.lineWidth = 0.07 * tile
  context.beginPath()
  context.ellipse(x, y, radius, radius * 0.34, 0, 0, 2 * Math.PI)
  context.stroke()

  // These fly, so there are none if nothing should move (ANI-5).
  if (!appMotion.isReduced) {
    context.fillStyle = '#ffe89a'
    context.strokeStyle = '#a8744a'
    context.lineWidth = 0.02 * tile
    for (let spark = 0; spark < SPARKS; spark++) {
      const angle = (spark / SPARKS) * 2 * Math.PI
      // Some are faster than others.
      const height = (0.2 + (1.3 + 0.25 * (spark % 3)) * rise(part)) * tile
      const sparkX = x + 0.62 * tile * Math.cos(angle)
      const sparkY = y - height + 0.2 * tile * Math.sin(angle)
      drawStar(context, sparkX, sparkY, 0.09 * tile)
    }
  }
  context.restore()
}

/** Draws a star with four points. */
export function drawStar(context: CanvasRenderingContext2D, x: number, y: number, radius: number) {
  context.beginPath()
  for (let point = 0; point < 8; point++) {
    const [angle, length] = [(point / 4) * Math.PI, point % 2 ? radius * 0.4 : radius]
    context.lineTo(x + length * Math.cos(angle), y + length * Math.sin(angle))
  }
  context.closePath()
  context.fill()
  context.stroke()
}
