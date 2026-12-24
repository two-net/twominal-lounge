import type { Facing, Tile } from './map'

/**
 * Where someone is, or will be at the end of the step that they are taking. Whoever is
 * on a seat is sitting (MAP-7).
 */
export interface Spot extends Tile {
  facing: Facing
}

// The service has the same times in `src/map.rs` and `src/visits.rs`, and refuses
// anyone who is faster.
const STEP_MS = 200
const TURN_MS = 100

/** How long the legs keep moving while the next step is on its way. */
const PAUSE_MS = 80

/**
 * Something that glides from one tile to the next. This changes with every frame, so Svelte
 * does not watch it.
 */
export abstract class Mover {
  /** Where it is on the screen, in tiles. */
  x: number
  y: number
  facing: Facing
  /** How far it has walked, in tiles. */
  distance = 0
  isWalking = false
  /** The step in progress, or the last one. */
  #from: Tile
  #to: Tile
  /** How long this step takes, and how much of that is left. */
  #duration = 1
  #left = 0
  #stoodFor = PAUSE_MS

  constructor({ x, y, facing }: Spot) {
    this.x = x
    this.y = y
    this.facing = facing
    this.#from = this.#to = { x, y }
  }

  /** The tile where it is on the screen, or will be at the end of the step in progress. */
  get at(): Tile {
    return this.#to
  }

  protected get isBusy() {
    return this.#left > 0
  }

  /** Whether the step in progress leads somewhere, unlike a turn. */
  protected get isMoving() {
    return this.isBusy && this.#length() > 0
  }

  /** Begins a step, or a turn if the spot is on the same tile. */
  protected begin(spot: Spot) {
    this.facing = spot.facing
    this.#from = this.#to
    this.#to = { x: spot.x, y: spot.y }
    const length = this.#length()
    this.#duration = this.#left = length ? length * STEP_MS : TURN_MS
  }

  /** Goes on with the step in progress, and returns the time that is left after it. */
  protected proceed(ms: number): number {
    const used = Math.min(ms, this.#left)
    this.#left -= used
    this.distance += (used / this.#duration) * this.#length()
    const part = 1 - this.#left / this.#duration
    this.x = this.#from.x + (this.#to.x - this.#from.x) * part
    this.y = this.#from.y + (this.#to.y - this.#from.y) * part
    return ms - used
  }

  /** Works out whether it walks, for those who learn of each step only when it begins. */
  protected settle(ms: number) {
    this.#stoodFor = this.isMoving ? 0 : this.#stoodFor + ms
    this.isWalking = this.#stoodFor < PAUSE_MS
  }

  protected jump({ x, y, facing }: Spot) {
    this.x = x
    this.y = y
    this.facing = facing
    this.#from = this.#to = { x, y }
    this.#left = 0
  }

  #length() {
    return Math.hypot(this.#to.x - this.#from.x, this.#to.y - this.#from.y)
  }
}
