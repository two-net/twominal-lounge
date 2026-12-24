import type { Gesture } from './emotes'
import { appMotion, Pace } from './motion.svelte'

/**
 * How someone is doing in fights at the moment when the service sends it. See
 * `src/combat.rs`.
 */
export interface Condition {
  /** From 0 to 1, which is full. At 0, they are knocked out. */
  health: number
  /** Until health is full again if nobody hits them, or until they get up. */
  recovers_in_ms: number
  /** Until the protection ends that they have from arriving or getting up. */
  protected_ms: number
}

/** Someone who was hit in a fight, and how they are doing after it. */
export interface Hit extends Condition {
  username: string
}

/** Goes on from the last condition, because the service only speaks up after a hit. */
export class Fighter {
  #health = 1
  #recoversAt = 0
  #protectedUntil = 0

  receive({ health, recovers_in_ms, protected_ms }: Condition) {
    const now = performance.now()
    this.#health = health
    this.#recoversAt = now + recovers_in_ms
    this.#protectedUntil = now + protected_ms
  }

  /** Ends the protection of someone who attacks. */
  expose() {
    this.#protectedUntil = 0
  }

  /** From 0 to 1, which is full. */
  get health(): number {
    return performance.now() < this.#recoversAt ? this.#health : 1
  }

  get isKnockedOut(): boolean {
    return this.health === 0
  }

  /** Whether they have just arrived or got up. */
  get isProtected(): boolean {
    return !this.isKnockedOut && performance.now() < this.#protectedUntil
  }
}

/** How long an avatar takes for each thing that it does in a fight (ANI-1). */
const durations = {
  attack: 300,
  hit: 260,
  /** It stays on the floor after that. */
  fall: 300,
  get_up: 400,
}

export type Move = keyof typeof durations

/** What an avatar does in a fight right now. It can attack and be hit at the same time. */
export class Moves {
  /** How long it has been doing each of them. */
  #since = new Map<Move, number>()
  #pace = new Pace<Move>()

  /** Does nothing if the avatar has done the same just now, or it would flash (ANI-6). */
  begin(move: Move) {
    if (this.#pace.allows(move)) this.#since.set(move, 0)
  }

  has(move: Move): boolean {
    return this.#since.has(move)
  }

  end(move: Move) {
    this.#since.delete(move)
  }

  /** Whether there is nothing that the avatar does in a fight. */
  get isOver(): boolean {
    return !this.#since.size
  }

  /** Lets time pass. */
  proceed(ms: number) {
    this.#pace.advance(ms)
    for (const [move, since] of this.#since) {
      if (move !== 'fall' && since + ms >= durations[move]) this.#since.delete(move)
      else this.#since.set(move, since + ms)
    }
  }

  /** What the avatar looks like, and how it moves as a whole, unless it does nothing. */
  animate(): Animation | undefined {
    if (this.isOver) return
    const [fall, getUp] = [this.#since.get('fall'), this.#part('get_up')]
    if (fall !== undefined || getUp !== undefined) {
      const down = fall === undefined ? 1 - getUp! : Math.min(fall / durations.fall, 1)
      const isStill = fall === undefined || appMotion.isReduced
      return {
        pose: 'out',
        gesture: isStill ? 0 : Math.floor(fall / STAR_MS) % poses.out.length,
        forward: 0,
        back: 0,
        // Slowly at first, as everything falls
        down: down * down,
      }
    }
    const [attack, hit] = [this.#part('attack'), this.#part('hit')]
    return {
      pose: attack === undefined ? 'hit' : 'attack',
      gesture: attack === undefined || (attack > 0.15 && attack < 0.75) ? 0 : 1,
      forward: attack === undefined ? 0 : Math.sin(Math.PI * attack ** 0.6),
      back: hit === undefined ? 0 : Math.sin(Math.PI * hit ** 0.6),
      down: 0,
    }
  }

  /** From 0 to 1, how much of a move is over. */
  #part(move: Move): number | undefined {
    const since = this.#since.get(move)
    return since === undefined ? undefined : since / durations[move]
  }
}

export type FightPose = 'attack' | 'hit' | 'out'

/** All but the first two go from 0 to 1. */
export interface Animation {
  pose: FightPose
  /** Which picture of the pose it is. */
  gesture: number
  /** How far the avatar leaps to where it looks. */
  forward: number
  /** How far it leans to the other side. */
  back: number
  /** How far it has fallen over. */
  down: number
}

/** How long the stars around the head stay where they are. */
const STAR_MS = 450

const poses: Record<FightPose, readonly Gesture[]> = {
  attack: [
    {
      front: ['M20 54Q10 62 22 61', 'M44 54Q50 64 38 71'],
      back: ['M20 54Q9 58 15 47', 'M44 54Q58 46 53 27'],
      side: ['M32 54Q40 65 46 56', 'M32 54L58 51'],
      over: 'body',
      stride: 1,
    },
    {
      front: ['M20 54Q10 62 22 61', 'M44 54Q56 60 47 54'],
      back: ['M20 54Q9 58 15 47', 'M44 54Q56 58 52 46'],
      side: ['M32 54Q40 65 46 56', 'M32 54Q26 66 42 60'],
      over: 'body',
    },
  ],
  hit: [
    {
      front: ['M20 54Q8 54 9 43', 'M44 54Q56 54 55 43'],
      side: ['M32 54Q44 60 49 48', 'M32 54Q44 66 52 55'],
      face: 'hurt',
      marks: 'clap',
    },
  ],
  out: [false, true].map((isFurther) => ({
    front: ['M20 54Q10 52 5 45', 'M44 54Q54 52 59 45'] as const,
    side: ['M32 54Q42 52 48 45', 'M32 54Q24 58 17 52'] as const,
    face: 'hurt',
    marks: 'stars',
    isFurther,
  })),
}

export function fightGestures(pose: FightPose): readonly Gesture[] {
  return poses[pose]
}
