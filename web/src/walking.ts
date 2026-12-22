import { canStep, directions, findPath, type Facing, type Tile } from './map'

/** Where someone is, or will be at the end of the step that they are taking. */
export interface Spot extends Tile {
  facing: Facing
}

// The service has the same times in `src/map.rs` and `src/visits.rs`, and refuses
// anyone who is faster.
const STEP_MS = 200
const TURN_MS = 100

/**
 * The most time that counts between two frames. After a longer break, such as in a
 * hidden tab, the avatar goes on from where it was.
 */
const MAX_FRAME_MS = 100

/** Someone further behind than this jumps to where they are. */
const MAX_STEPS_BEHIND = 10

/** How long the legs keep moving while the next step is on its way. */
const PAUSE_MS = 80

/** An avatar on the map. This changes with every frame, so Svelte does not watch it. */
abstract class Walker {
  /** Where the avatar is on the screen, in tiles. */
  x: number
  y: number
  facing: Facing
  /** How far the avatar has walked, in tiles. */
  distance = 0
  isWalking = false
  /** The step in progress, or the last one. */
  #from: Tile
  #to: Tile
  /** How long this step takes, and how much of that is left. */
  #duration = 1
  #left = 0

  constructor({ x, y, facing }: Spot) {
    this.x = x
    this.y = y
    this.facing = facing
    this.#from = this.#to = { x, y }
  }

  /** Lets time pass. */
  abstract advance(ms: number): void

  protected get isBusy() {
    return this.#left > 0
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

  protected jump({ x, y, facing }: Spot) {
    this.x = x
    this.y = y
    this.facing = facing
    this.#from = this.#to = { x, y }
    this.#left = 0
  }

  /** Whether the step in progress leads somewhere, unlike a turn. */
  protected get isMoving() {
    return this.isBusy && this.#length() > 0
  }

  #length() {
    return Math.hypot(this.#to.x - this.#from.x, this.#to.y - this.#from.y)
  }
}

/**
 * The avatar of the user. It walks at once and tells the service about it, which
 * puts it back if that was not possible.
 */
export class Me extends Walker {
  #spot: Spot
  /** The keys that are held down, the latest one last. */
  #held: Facing[] = []
  /** A key that was pressed since the last step, even if it is up again. */
  #pressed: Facing | undefined
  /** The way to the spot that the user has clicked. */
  #path: Tile[] = []
  #send: (spot: Spot) => void

  constructor(spot: Spot, send: (spot: Spot) => void) {
    super(spot)
    this.#spot = spot
    this.#send = send
  }

  /** The tile that the avatar is on its way to after a click. */
  get goal(): Tile | undefined {
    return this.#path.at(-1)
  }

  press(direction: Facing) {
    this.#pressed = direction
    this.#held = [...this.#held.filter((held) => held !== direction), direction]
  }

  release(direction: Facing) {
    this.#held = this.#held.filter((held) => held !== direction)
  }

  releaseAll() {
    this.#held = []
    this.#pressed = undefined
  }

  /** Walks to a tile, or as close to it as possible (MAP-2). */
  walkTo(tile: Tile) {
    this.#path = findPath(this.#spot, tile)
  }

  putBack(spot: Spot) {
    this.#spot = spot
    this.#path = []
    this.jump(spot)
  }

  advance(ms: number) {
    let left = this.proceed(Math.min(ms, MAX_FRAME_MS))
    while (left > 0) {
      const next = this.#next()
      if (!next) break
      this.#spot = next
      this.#send(next)
      this.begin(next)
      left = this.proceed(left)
    }
    this.isWalking = this.isMoving
  }

  /** Where to go now. Keys come first. */
  #next(): Spot | undefined {
    const keys = this.#held.length || !this.#pressed ? this.#held : [this.#pressed]
    this.#pressed = undefined
    const horizontal = keys.findLast((key) => key === 'left' || key === 'right')
    const vertical = keys.findLast((key) => key === 'up' || key === 'down')
    if (horizontal || vertical) {
      this.#path = []
      const x = horizontal ? directions[horizontal].x : 0
      const y = vertical ? directions[vertical].y : 0
      // Along a wall, only one of the two keys leads somewhere.
      return this.#step(x, y) ?? this.#step(x, 0) ?? this.#step(0, y) ?? this.#turn(keys.at(-1)!)
    }

    const tile = this.#path.shift()
    return tile && this.#step(tile.x - this.#spot.x, tile.y - this.#spot.y)
  }

  #step(x: number, y: number): Spot | undefined {
    if ((!x && !y) || !canStep(this.#spot, x, y)) return
    const horizontal = x && (x < 0 ? 'left' : 'right')
    const vertical = y && (y < 0 ? 'up' : 'down')
    // On the way to a corner, whoever faces one of its sides already keeps to it.
    const facing = (vertical === this.#spot.facing && vertical) || horizontal || vertical
    return { x: this.#spot.x + x, y: this.#spot.y + y, facing: facing || this.#spot.facing }
  }

  /** Looks at what is in the way. */
  #turn(facing: Facing): Spot | undefined {
    return facing === this.#spot.facing ? undefined : { ...this.#spot, facing }
  }
}

/**
 * The avatar of someone else. It glides from one tile to the next, also if the
 * network delivers the steps unevenly (ANI-3).
 */
export class Other extends Walker {
  #last: Spot
  /** The steps that the avatar still has to take. */
  #waiting: Spot[] = []
  #stoodFor = PAUSE_MS

  constructor(spot: Spot) {
    super(spot)
    this.#last = spot
  }

  /** Goes to where the service says that this person is. */
  receive({ x, y, facing }: Spot) {
    const last = this.#last
    if (last.x === x && last.y === y && last.facing === facing) return
    this.#last = { x, y, facing }
    this.#waiting.push(this.#last)
    const isNextTo = Math.abs(last.x - x) <= 1 && Math.abs(last.y - y) <= 1
    if (!isNextTo || this.#waiting.length > MAX_STEPS_BEHIND) {
      this.#waiting = []
      this.jump(this.#last)
    }
  }

  advance(ms: number) {
    // Whoever is behind catches up little by little.
    let left = this.proceed(ms * (1 + 0.15 * this.#waiting.length))
    while (left > 0) {
      const next = this.#waiting.shift()
      if (!next) break
      this.begin(next)
      left = this.proceed(left)
    }
    this.#stoodFor = this.isMoving ? 0 : this.#stoodFor + ms
    this.isWalking = this.#stoodFor < PAUSE_MS
  }
}
