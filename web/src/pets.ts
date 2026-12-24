import type { NamedPet, PetKind } from './appearance'
import { areaName, canStep, directions, findPath, isFree, type Facing, type Tile } from './map'
import { appMotion } from './motion.svelte'
import { Mover, type Spot } from './mover'
import { drawStar, fade, LEVEL_UP_MS, Moment, rise } from './training'
import type { Walker } from './walking'

/** A pet that has further to go than this reappears beside its owner (PET-4). */
const MAX_TILES_BEHIND = 8

/** How long the owner has to stay still until the pet sleeps (ANI-1), and until it wakes up. */
const SLEEP_AFTER_MS = 30_000
const WAKE_MS = 400

/** How long a pet that was played with stays awake at least. */
const AWAKE_AFTER_PLAY_MS = 5000

/** How long the owner has to stay still in front of the pet until it goes where people see it. */
const STEP_ASIDE_AFTER_MS = 250

const HAPPY_MS = 1500

/** How long it takes to appear. */
const APPEAR_MS = 200

/** One step with each leg, and a moment with all feet on the ground in between. */
const gait = [1, 0, -1, 0] as const

/** How each kind walks: how high it hops, in tiles, and how far it leans, in radians. */
const walks: Record<PetKind, { hop: number; lean: number }> = {
  cat: { hop: 0.02, lean: 0 },
  dog: { hop: 0.05, lean: 0.03 },
  rabbit: { hop: 0.16, lean: 0 },
  fox: { hop: 0.03, lean: 0 },
  hedgehog: { hop: 0.01, lean: 0.03 },
  duck: { hop: 0.01, lean: 0.1 },
}

export type PetMood = 'awake' | 'happy' | 'asleep'

/** What a pet looks like right now, and how it moves as a whole. */
export interface PetPose {
  facing: Facing
  stride: -1 | 0 | 1
  mood: PetMood
  /** How high it is above the floor, in tiles. */
  hop: number
  /** How far it leans, in radians. */
  lean: number
  /** How much higher it looks than it is. */
  stretch: number
  /** From 0 to 1, how much of it has appeared. */
  size: number
}

/**
 * A pet on the map, which follows its owner (PET-4). Every app works out by itself where that
 * is, from the steps of the owner. The service does not know, so a pet never blocks anyone and
 * nobody can hit it (PET-6).
 */
export class Pet extends Mover {
  readonly kind: PetKind
  name: string | null
  /**
   * The steps to the tile where the owner is. They have walked there too, so this leads around
   * furniture and through doorways. It ends beside a seat.
   */
  #trail: Tile[] = []
  /** Whether it has left the trail to stand beside the owner, until they walk on. */
  #isAside = false
  /** Where the owner was the last time. */
  #ownerAt: Tile
  /** How long the owner has been still. */
  #stillMs = 0
  #wakesInMs = 0
  #appearedMs = 0
  readonly #happy = new Moment<true>(HAPPY_MS)
  readonly #party = new Moment<true>(LEVEL_UP_MS)

  constructor({ kind, name }: NamedPet, owner: Walker) {
    super(beside(owner))
    this.kind = kind
    this.name = name
    this.#ownerAt = owner.at
    this.#trail = this.#wayTo(owner.at) ?? []
  }

  /** Shows that someone plays with it (PET-5). */
  play() {
    // Many people can do this at once, and it would never get far if each of them began it again.
    if (!this.#happy.now) this.#happy.begin(true)
    this.#stillMs = Math.min(this.#stillMs, SLEEP_AFTER_MS - AWAKE_AFTER_PLAY_MS)
  }

  /** Celebrates the new level of its owner (ANI-1). */
  celebrate() {
    this.#party.begin(true)
    this.#stillMs = 0
  }

  /** Lets time pass, after the owner has moved. */
  advance(ms: number, owner: Walker) {
    this.#appearedMs += ms
    this.#happy.advance(ms)
    this.#party.advance(ms)
    this.#wakesInMs = Math.max(0, this.#wakesInMs - ms)

    const hasMoved = !isSame(owner.at, this.#ownerAt)
    if (owner.isStill && !hasMoved) {
      this.#stillMs += ms
    } else {
      if (this.#isAsleep) this.#wakesInMs = WAKE_MS
      this.#stillMs = 0
    }
    if (hasMoved) this.#follow(owner)

    // Nothing that a pet does holds it up for long, or others could keep it from its owner.
    let left = this.proceed(ms * (1 + 0.15 * Math.max(0, this.#trail.length - 1)))
    while (left > 0 && !this.#wakesInMs) {
      const next = this.#next(owner)
      if (!next) break
      this.begin(next)
      left = this.proceed(left)
    }
    this.settle(ms)
  }

  pose(now: number): PetPose {
    const appeared = Math.min(this.#appearedMs / APPEAR_MS, 1)
    const pose = { facing: this.facing, stride: 0, hop: 0, lean: 0, stretch: 1, size: appeared }
    const [party, happy] = [this.#party.now, this.#happy.now]
    const mood = party || happy ? 'happy' : this.#isAsleep ? 'asleep' : 'awake'
    if (this.isWalking) {
      const { hop, lean } = walks[this.kind]
      const beat = 1.5 * Math.PI * this.distance
      const stride = gait[Math.floor(this.distance * 3) % gait.length]!
      const swing = Math.sin(beat)
      return { ...pose, mood, stride, hop: hop * Math.abs(swing), lean: lean * swing }
    }
    if (party || happy) {
      const [times, height] = party ? [6, 0.24] : [4, 0.14]
      const jump = Math.abs(Math.sin(Math.PI * times * (party ?? happy)!.part))
      const hop = appMotion.isReduced ? 0 : height * jump
      // So that everyone can see its face
      return { ...pose, facing: 'down', mood, stride: 0, hop }
    }
    // Each one breathes at a moment of its own, and more slowly while it sleeps.
    const [depth, ms] = mood === 'asleep' ? [0.035, 900] : [0.02, 420]
    const breath = appMotion.isReduced ? 0 : depth * Math.sin(now / ms + this.#ownerAt.x)
    return { ...pose, mood, stride: 0, stretch: 1 + breath }
  }

  /** Draws what shows around a pet whose feet are at `x`, `y`: hearts, stars, or that it sleeps. */
  drawMood(context: CanvasRenderingContext2D, x: number, y: number, tile: number, now: number) {
    const [party, happy] = [this.#party.now, this.#happy.now]
    if (party) drawStars(context, x, y, tile, party.part)
    if (happy) drawHearts(context, x, y, tile, happy.part)
    else if (!party && this.#isAsleep) drawSleep(context, x, y, tile, now)
  }

  get #isAsleep() {
    return this.#stillMs >= SLEEP_AFTER_MS && !this.isWalking
  }

  /** Keeps the trail leading to the owner, who is on another tile now. */
  #follow(owner: Walker) {
    this.#ownerAt = owner.at
    this.#isAside = false
    const trail = this.#wayTo(owner.at)
    if (trail && lengthOf([this.at, ...trail]) <= MAX_TILES_BEHIND) {
      this.#trail = trail
      return
    }
    this.jump(beside(owner))
    this.#appearedMs = 0
    this.#trail = this.#wayTo(owner.at) ?? []
  }

  /** The steps from the pet to its owner, or nothing if there is no way. */
  #wayTo(owner: Tile): Tile[] | undefined {
    if (isSame(this.at, owner)) return []
    const trail = this.#trail
    const end = trail.at(-1) ?? this.at
    // Pets stay on the floor, so the way ends in front of the seat.
    const isThere = (tile: Tile) =>
      isFree(owner.x, owner.y) ? isSame(tile, owner) : isBeside(tile, owner)
    if (isThere(end)) return trail
    // The owner has turned back or walked past the pet.
    const index = trail.findIndex(isThere)
    if (index >= 0) return trail.slice(0, index + 1)
    if (leadsTo(this.at, owner)) return [owner]
    if (leadsTo(end, owner)) return [...trail, owner]
    // They have not walked there, or have got up on another side of the seat.
    const path = findPath(this.at, owner)
    return isThere(path.at(-1) ?? this.at) ? path : undefined
  }

  #next(owner: Walker): Spot | undefined {
    if (this.#isAside) return
    // One tile behind the owner, or beside the seat where they are
    const end = isFree(this.#ownerAt.x, this.#ownerAt.y) ? 1 : 0
    if (this.#trail.length > end) return this.#towards(this.#trail.shift()!)

    if (this.#stillMs < STEP_ASIDE_AFTER_MS || !isHidden(this.at, this.#ownerAt)) return
    const aside = around(owner).find((tile) => {
      return !isHidden(tile, this.#ownerAt) && leadsTo(this.at, tile)
    })
    if (!aside) return
    this.#isAside = true
    // The way back
    this.#trail.unshift(this.at)
    return this.#towards(aside)
  }

  /** A step to a tile next to the pet. */
  #towards({ x, y }: Tile): Spot {
    const [across, down] = [x - this.at.x, y - this.at.y]
    const facing = across ? (across < 0 ? 'left' : 'right') : down < 0 ? 'up' : 'down'
    return { x, y, facing }
  }
}

function isSame(one: Tile, other: Tile) {
  return one.x === other.x && one.y === other.y
}

/** How long a way is, in tiles. A diagonal step is longer than the others. */
function lengthOf(way: Tile[]) {
  const steps = way.slice(1).map((tile, index) => {
    return Math.hypot(tile.x - way[index]!.x, tile.y - way[index]!.y)
  })
  return steps.reduce((sum, step) => sum + step, 0)
}

/** Whether two tiles share a side, which is where people sit down from. */
function isBeside(one: Tile, other: Tile) {
  return Math.abs(one.x - other.x) + Math.abs(one.y - other.y) === 1
}

/** Whether a tile is one step away. */
function leadsTo(from: Tile, to: Tile) {
  const [x, y] = [to.x - from.x, to.y - from.y]
  return Math.abs(x) <= 1 && Math.abs(y) <= 1 && canStep(from, x, y)
}

/** Whether an avatar is in front of a pet, because it is on the same tile or on the next one. */
function isHidden(pet: Tile, owner: Tile) {
  return pet.x === owner.x && (pet.y === owner.y || pet.y === owner.y - 1)
}

/**
 * The tiles around someone, the best ones for a pet first: left and right of them, and behind
 * them if they look to one of these sides. Those on the other side of a door come last.
 */
function around({ at, facing }: Walker): Tile[] {
  const side = -directions[facing].x || 1
  const tiles = [
    { x: at.x + side, y: at.y },
    { x: at.x - side, y: at.y },
    ...[1, -1].flatMap((down) => [side, -side, 0].map((x) => ({ x: at.x + x, y: at.y + down }))),
  ]
  const isInside = (tile: Tile) => areaName(tile) === areaName(at)
  return [...tiles.filter(isInside), ...tiles.filter((tile) => !isInside(tile))]
}

/** Where a pet appears: on a free tile one step away from its owner. */
function beside(owner: Walker): Spot {
  const tile = around(owner).find((tile) => leadsTo(owner.at, tile)) ?? owner.at
  return { x: tile.x, y: tile.y, facing: owner.facing }
}

const HEART = 'M0 .9C-1.5-.2-1-1-.5-1C-.2-1 0-.8 0-.5C0-.8 .2-1 .5-1C1-1 1.5-.2 0 .9Z'

/** Draws the hearts above a happy pet. They rise once, and stay still if nothing should move. */
function drawHearts(
  context: CanvasRenderingContext2D,
  x: number,
  y: number,
  tile: number,
  part: number,
) {
  context.save()
  context.fillStyle = '#f2607d'
  context.strokeStyle = '#fff'
  context.lineWidth = 0.35
  context.globalAlpha = fade(part)
  for (const [across, up, size] of [
    [-0.34, 0.72, 0.1],
    [0.04, 0.95, 0.13],
    [0.36, 0.76, 0.09],
  ] as const) {
    context.save()
    context.translate(x + across * tile, y - (up + 0.35 * rise(part)) * tile)
    context.scale(size * tile, size * tile)
    const heart = new Path2D(HEART)
    context.stroke(heart)
    context.fill(heart)
    context.restore()
  }
  context.restore()
}

/** Draws the stars around a pet whose owner has a new level. */
function drawStars(
  context: CanvasRenderingContext2D,
  x: number,
  y: number,
  tile: number,
  part: number,
) {
  context.save()
  context.globalAlpha = fade(part)
  context.fillStyle = '#ffe89a'
  context.strokeStyle = '#a8744a'
  context.lineWidth = 0.02 * tile
  for (let star = 0; star < 5; star++) {
    const angle = Math.PI * (1.1 + 0.2 * star)
    const distance = (0.5 + 0.25 * rise(part)) * tile
    const starY = y - 0.35 * tile + distance * Math.sin(angle)
    drawStar(context, x + distance * Math.cos(angle), starY, 0.09 * tile)
  }
  context.restore()
}

const SLEEP_BEAT_MS = 2700

/** Draws letters above a pet that sleeps. They rise slowly, unless nothing should move. */
function drawSleep(
  context: CanvasRenderingContext2D,
  x: number,
  y: number,
  tile: number,
  now: number,
) {
  context.save()
  context.textAlign = 'center'
  context.textBaseline = 'middle'
  context.lineJoin = 'round'
  context.strokeStyle = '#fff'
  context.fillStyle = '#5a6a8c'
  const letters = 3
  for (let letter = 0; letter < letters; letter++) {
    const start = letter / letters
    const part = appMotion.isReduced ? start + 0.2 : (now / SLEEP_BEAT_MS + start) % 1
    const size = (0.14 + 0.1 * part) * tile
    context.globalAlpha = Math.min(part / 0.2, 1, (1 - part) / 0.3)
    context.font = `800 ${size}px system-ui, sans-serif`
    context.lineWidth = size * 0.25
    const [letterX, letterY] = [x + (0.2 + 0.25 * part) * tile, y - (0.55 + 0.5 * part) * tile]
    context.strokeText('z', letterX, letterY)
    context.fillText('z', letterX, letterY)
  }
  context.restore()
}
