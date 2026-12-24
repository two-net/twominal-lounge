import { EMOTE_MS, type Emote } from './emotes'
import { Fighter, Moves, type Condition } from './fighting'
import {
  canStep,
  directions,
  findPath,
  findPathTo,
  seatFacing,
  type Facing,
  type Tile,
} from './map'
import { GAIN_MS, LEVEL_UP_MS, Moment } from './training'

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

/** How long it takes until the next emote can begin. The service has this too. */
const EMOTE_GAP_MS = 500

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
  /** What the avatar plays at the moment. */
  emote: Emote | undefined
  /** How long it has been playing that. */
  emoteMs = 0
  /** How this person is doing in fights. */
  readonly fighter = new Fighter()
  /** What the avatar does in a fight. A step does not end this, unlike an emote. */
  readonly moves = new Moves()
  /** The new level that this person celebrates. Nothing else that they do ends this. */
  readonly newLevel = new Moment<number>(LEVEL_UP_MS)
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

  /** Whether the avatar has arrived on a seat. */
  get isSitting() {
    return !this.isMoving && seatFacing(this.#to) !== undefined
  }

  protected get isBusy() {
    return this.#left > 0
  }

  /** Begins a step, or a turn if the spot is on the same tile. This ends an emote. */
  protected begin(spot: Spot) {
    this.emote = undefined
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

  /** Plays an emote from the start. */
  protected play(emote: Emote) {
    this.emote = emote
    this.emoteMs = 0
  }

  /** Goes on with the emote, if there is one. */
  protected proceedEmote(ms: number) {
    this.emoteMs += ms
    if (this.emoteMs >= EMOTE_MS) this.emote = undefined
  }

  /** Shows an attack (PVP-4). */
  protected strike() {
    this.emote = undefined
    this.moves.begin('attack')
  }

  /** Shows that someone has hit this person, and how they are doing after it. */
  takeHit(condition: Condition) {
    this.fighter.receive(condition)
    // Many people can attack at once, and it would never get far if each of them began it again.
    if (!this.moves.has('hit')) this.moves.begin('hit')
  }

  /** Shows that this person has reached a new level, and how they are doing now (TRN-7). */
  levelUp(level: number, condition: Condition) {
    this.fighter.receive(condition)
    this.newLevel.begin(level)
    if (!this.isBusy && !this.fighter.isKnockedOut) this.play('cheer')
  }

  /** Goes on with the fight and with what has come of it, if there is anything. */
  protected proceedFight(ms: number) {
    this.moves.proceed(ms)
    this.newLevel.advance(ms)
    const { isKnockedOut } = this.fighter
    if (isKnockedOut === this.moves.has('fall')) return
    if (isKnockedOut) {
      this.emote = undefined
      this.moves.begin('fall')
    } else {
      this.moves.end('fall')
      this.moves.begin('get_up')
    }
  }

  protected jump({ x, y, facing }: Spot) {
    this.emote = undefined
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

/** What the avatar of the user needs from the rest of the app. */
export interface Surroundings {
  /** Tells the service about a step or a turn. */
  move(to: Spot): void
  /** Tells the service about an emote. */
  emote(emote: Emote): void
  /** Tells the service about an attack. */
  attack(): void
  /** Whether the user can attack anything where they are, unless they are knocked out. */
  canFight(): boolean
  /** The shortest time between two attacks. */
  attackGapMs(): number
  /** Whether someone else sits on a seat. */
  isTaken(seat: Tile): boolean
  /** Whether no closed door is between two tiles next to each other. */
  canPass(from: Tile, to: Tile): boolean
}

/**
 * How a walk to someone ends: beside them, because they have left the lounge, at the
 * closed door of the room where they are, or because the user has done something else.
 */
export type WalkEnd = 'arrived' | 'left' | 'blocked' | 'stopped'

/** Someone that the user walks to. */
interface Target {
  /** Where this person is by now, or nothing if they have left. */
  find: () => Tile | undefined
  /** Where the path leads to. */
  tile?: Tile
  onend: (how: WalkEnd) => void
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
  /** The way to the spot that the user has clicked, or to `#target`. */
  #path: Tile[] = []
  #target: Target | undefined
  /** Whether the user wants to sit down after this step. */
  #wantsSeat = false
  /** Where the avatar has sat down from. */
  #besideSeat: Tile
  /** What the user wants to play as soon as the avatar stands still or sits. */
  #nextEmote: Emote | undefined
  #sinceEmote = EMOTE_GAP_MS
  /** Whether the key for attacks is held down. */
  #holdsAttack = false
  /** Whether it was pressed since the last attack, even if it is up again. */
  #wantsAttack = false
  #sinceAttack = Infinity
  /** The EXP that the user has just got. Others do not see this. */
  readonly gained = new Moment<number>(GAIN_MS)
  #surroundings: Surroundings

  constructor(spot: Spot, surroundings: Surroundings) {
    super(spot)
    this.#spot = this.#besideSeat = spot
    this.#surroundings = surroundings
  }

  /** Where the user is, or will be at the end of the step in progress. */
  get tile(): Tile {
    return this.#spot
  }

  /** The tile that the avatar is on its way to, unless the user steers it with the keys. */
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
    this.#holdsAttack = false
  }

  /** Attacks as soon as possible, and again and again until `stopAttacking` (PVP-4). */
  attack() {
    this.#holdsAttack = this.#wantsAttack = true
  }

  stopAttacking() {
    this.#holdsAttack = false
  }

  /** Walks to a tile, or as close to it as possible (MAP-2). */
  walkTo(tile: Tile) {
    this.#stop()
    this.#path = findPath(this.#spot, tile)
  }

  /**
   * Walks to someone, and follows them if they walk on (MAP-6). `onend` is called once,
   * when that is over.
   */
  walkToPerson(find: Target['find'], onend: Target['onend']) {
    this.#stop()
    this.#target = { find, onend }
  }

  /** Sits down, if there is a free seat beside the avatar (MAP-7). */
  interact() {
    this.#wantsSeat = true
  }

  /** Plays an emote (ANI-2). Whoever keeps walking does not get to it. */
  react(emote: Emote) {
    this.#nextEmote = emote
  }

  /** Shows new EXP (TRN-3). */
  gain(exp: number) {
    if (exp > 0) this.gained.begin(exp)
  }

  putBack(spot: Spot) {
    this.#spot = spot
    this.#stop()
    this.jump(spot)
  }

  advance(ms: number) {
    let left = this.proceed(Math.min(ms, MAX_FRAME_MS))
    while (left > 0) {
      const next = this.#next()
      if (!next) break
      // Whoever goes on after this step does not get to the emote.
      if (this.#held.length || this.#path.length) this.#nextEmote = undefined
      this.#spot = next
      this.#surroundings.move(next)
      this.begin(next)
      left = this.proceed(left)
    }
    this.isWalking = this.isMoving

    this.#sinceEmote += ms
    this.proceedEmote(ms)
    // There is only time left if there was nowhere to go.
    if (this.#nextEmote && left > 0 && this.#sinceEmote >= EMOTE_GAP_MS) {
      this.play(this.#nextEmote)
      this.#surroundings.emote(this.#nextEmote)
      this.#nextEmote = undefined
      this.#sinceEmote = 0
    }
    this.proceedFight(ms)
    this.gained.advance(ms)
    this.#fight(ms)
  }

  /** Attacks if the user wants to, also on the way to somewhere. */
  #fight(ms: number) {
    this.#sinceAttack += ms
    if (this.fighter.isKnockedOut || !this.#surroundings.canFight()) this.#wantsAttack = false
    else if (
      (this.#wantsAttack || this.#holdsAttack) &&
      this.#sinceAttack >= this.#surroundings.attackGapMs()
    ) {
      this.strike()
      this.#surroundings.attack()
      this.#wantsAttack = false
      this.#sinceAttack = 0
    }
  }

  /** Where to go now. A seat comes first, and then the keys. */
  #next(): Spot | undefined {
    if (this.fighter.isKnockedOut) {
      // Keys that are still down work again after getting up.
      this.#stop()
      this.#pressed = this.#nextEmote = undefined
      this.#wantsSeat = false
      return
    }
    const seat = this.#wantsSeat ? this.#seat() : undefined
    this.#wantsSeat = false
    if (seat) {
      this.#besideSeat = this.#spot
      // Keys that are still down would make the avatar stand up again.
      this.releaseAll()
      this.#stop()
      return seat
    }

    const keys = this.#held.length || !this.#pressed ? this.#held : [this.#pressed]
    this.#pressed = undefined
    const horizontal = keys.findLast((key) => key === 'left' || key === 'right')
    const vertical = keys.findLast((key) => key === 'up' || key === 'down')
    if (horizontal || vertical) {
      this.#stop()
      const x = horizontal ? directions[horizontal].x : 0
      const y = vertical ? directions[vertical].y : 0
      // Along a wall, only one of the two keys leads somewhere.
      const step = this.#step(x, y) ?? this.#step(x, 0) ?? this.#step(0, y)
      return step ?? this.#standUp() ?? this.#turn(keys.at(-1)!)
    }

    this.#follow()
    const tile = this.#path.shift()
    if (!tile) return
    const step = this.#step(tile.x - this.#spot.x, tile.y - this.#spot.y)
    // Paths lead around everything but closed doors.
    if (!step) this.#stop('blocked')
    return step
  }

  /** Keeps the path leading to the person that the user walks to, if there is one. */
  #follow() {
    const target = this.#target
    if (!target) return
    const tile = target.find()
    if (!tile) return this.#stop('left')
    if (tile.x !== target.tile?.x || tile.y !== target.tile.y) {
      target.tile = tile
      this.#path = findPathTo(this.#spot, tile)
    }
    if (!this.#path.length) this.#stop('arrived')
  }

  /** Forgets where the avatar was going. */
  #stop(how: WalkEnd = 'stopped') {
    const target = this.#target
    this.#target = undefined
    this.#path = []
    target?.onend(how)
  }

  #step(x: number, y: number): Spot | undefined {
    if ((!x && !y) || !canStep(this.#spot, x, y)) return
    const to = { x: this.#spot.x + x, y: this.#spot.y + y }
    if (!this.#surroundings.canPass(this.#spot, to)) return
    const horizontal = x && (x < 0 ? 'left' : 'right')
    const vertical = y && (y < 0 ? 'up' : 'down')
    // On the way to a corner, whoever faces one of its sides already keeps to it.
    const facing = (vertical === this.#spot.facing && vertical) || horizontal || vertical
    return { ...to, facing: facing || this.#spot.facing }
  }

  /** A free seat beside the avatar. The one that it looks at is the first choice. */
  #seat(): Spot | undefined {
    if (seatFacing(this.#spot)) return
    for (const { x, y } of [directions[this.#spot.facing], ...Object.values(directions)]) {
      const tile = { x: this.#spot.x + x, y: this.#spot.y + y }
      const facing = seatFacing(tile)
      if (facing && !this.#surroundings.isTaken(tile)) return { ...tile, facing }
    }
  }

  /**
   * Goes back to where the avatar has sat down from. At a table, that can be the only
   * way, and whoever wants to move should not have to find it.
   */
  #standUp(): Spot | undefined {
    if (!seatFacing(this.#spot)) return
    return this.#step(this.#besideSeat.x - this.#spot.x, this.#besideSeat.y - this.#spot.y)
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
  /** The steps that the avatar still has to take, and what it plays in between. */
  #waiting: (Spot | Emote | 'attack')[] = []
  #stoodFor = PAUSE_MS

  constructor(spot: Spot) {
    super(spot)
    this.#last = spot
  }

  /** Where this person is by now, even if the avatar is still on its way. */
  get tile(): Tile {
    return this.#last
  }

  /** Plays an emote where this person has played it. */
  react(emote: Emote) {
    // Nobody saw the last one if it is still waiting.
    if (typeof this.#waiting.at(-1) === 'string') this.#waiting.pop()
    this.#waiting.push(emote)
  }

  /** Shows an attack where this person has begun it. */
  attack() {
    // One is enough after a long break, such as in a hidden tab.
    if (this.#waiting.at(-1) !== 'attack') this.#waiting.push('attack')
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
    this.proceedEmote(ms)
    this.proceedFight(ms)
    // Whoever is behind catches up little by little.
    let left = this.proceed(ms * (1 + 0.15 * this.#waiting.length))
    while (left > 0) {
      const next = this.#waiting.shift()
      if (!next) break
      if (next === 'attack') {
        this.strike()
        continue
      }
      if (typeof next === 'string') {
        this.play(next)
        // After a long break, such as in a hidden tab, it is over already.
        this.proceedEmote(left)
        continue
      }
      this.begin(next)
      left = this.proceed(left)
    }
    this.#stoodFor = this.isMoving ? 0 : this.#stoodFor + ms
    this.isWalking = this.#stoodFor < PAUSE_MS
  }
}
