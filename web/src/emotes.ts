import { appMotion } from './motion.svelte'

/**
 * The reactions without words (ANI-2), in the order of their keys. The service has
 * the same ones in `src/visits.rs`.
 */
export const emotes = ['wave', 'clap', 'laugh', 'dance', 'cheer', 'cry'] as const

export type Emote = (typeof emotes)[number]

/** How long an avatar plays an emote. */
export const EMOTE_MS = 2500

/** One picture of an emote or a fight, for `AvatarPicture`. */
export interface Gesture {
  /**
   * The arms from the front, as paths from the shoulder to the hand. The first one is
   * on the left of the picture.
   */
  front: readonly [string, string]
  /** The same from behind, if the arms are not where they are from the front. */
  back?: readonly [string, string]
  /** The arms from the side, where the first one is further away. */
  side: readonly [string, string]
  /** What the arms are in front of. Without this, they are beside the body. */
  over?: 'body' | 'head'
  face?: 'laugh' | 'cheer' | 'cry' | 'hurt'
  /** Which leg is up, unless the avatar sits. */
  stride?: -1 | 0 | 1
  /** What flies off to both sides. This also shows an emote from behind. */
  marks?: 'laugh' | 'tears' | 'clap' | 'stars'
  /** Whether it has flown a bit further already. */
  isFurther?: boolean
}

interface Animation {
  /** These repeat until the time is over. */
  gestures: readonly Gesture[]
  gestureMs: number
  /** How the whole avatar moves. Each part goes from 0 to 1 and back once a beat. */
  beatMs: number
  /** How high it jumps, in tiles. */
  hop?: number
  /** How far it leans to each side, in radians. */
  lean?: number
  /** How much smaller it gets. */
  squash?: number
}

const restingLeft = 'M20 54L15 66'
const restingRight = 'M44 54L49 66'
const restingSide = 'M32 54L32 67'

const animations: Record<Emote, Animation> = {
  wave: {
    gestures: [
      { front: [restingLeft, 'M44 54Q55 54 56 37'], side: [restingSide, 'M32 54Q50 60 54 40'] },
      { front: [restingLeft, 'M44 54Q55 56 59 42'], side: [restingSide, 'M32 54Q50 62 59 46'] },
    ],
    gestureMs: 210,
    beatMs: 840,
    lean: 0.03,
  },
  clap: {
    gestures: [
      {
        front: ['M20 54Q12 67 30 60', 'M44 54Q52 67 34 60'],
        side: ['M32 54Q42 64 50 57', 'M32 54Q40 68 50 59'],
        over: 'body',
        marks: 'clap',
      },
      {
        front: ['M20 54Q10 66 22 62', 'M44 54Q54 66 42 62'],
        side: ['M32 54Q44 58 51 51', 'M32 54Q38 70 48 65'],
        over: 'body',
      },
    ],
    gestureMs: 170,
    beatMs: 680,
    hop: 0.02,
  },
  laugh: {
    gestures: [false, true].map((isFurther) => ({
      front: ['M20 54Q11 66 27 65', 'M44 54Q53 66 37 65'] as const,
      side: ['M32 54Q32 66 41 64', 'M32 54Q27 68 39 66'] as const,
      over: 'body',
      face: 'laugh',
      marks: 'laugh',
      isFurther,
    })),
    gestureMs: 180,
    beatMs: 360,
    lean: 0.025,
    squash: 0.06,
  },
  dance: {
    gestures: [
      {
        front: ['M20 54Q8 54 7 38', 'M44 54Q56 60 58 66'],
        side: ['M32 54L20 63', 'M32 54Q50 58 55 42'],
        stride: 1,
      },
      { front: ['M20 54Q9 60 7 54', 'M44 54Q55 60 57 54'], side: ['M32 54L46 60', 'M32 54L45 63'] },
      {
        front: ['M20 54Q8 60 6 66', 'M44 54Q56 54 57 38'],
        side: ['M32 54Q48 54 55 42', 'M32 54L20 64'],
        stride: -1,
      },
      { front: ['M20 54Q9 60 7 54', 'M44 54Q55 60 57 54'], side: ['M32 54L46 60', 'M32 54L45 63'] },
    ],
    gestureMs: 210,
    beatMs: 420,
    hop: 0.08,
    lean: 0.09,
  },
  cheer: {
    gestures: [
      {
        front: ['M20 54Q8 50 8 32', 'M44 54Q56 50 56 32'],
        side: ['M32 54Q54 54 53 28', 'M32 54Q56 56 58 32'],
        face: 'cheer',
      },
      {
        front: ['M20 54Q8 54 5 38', 'M44 54Q56 54 59 38'],
        side: ['M32 54Q54 56 55 34', 'M32 54Q55 60 60 38'],
        face: 'cheer',
      },
    ],
    gestureMs: 210,
    beatMs: 420,
    hop: 0.16,
  },
  cry: {
    gestures: [false, true].map((isFurther) => ({
      front: ['M20 54Q8 48 24 38', 'M44 54Q56 48 40 38'] as const,
      side: ['M32 54Q46 50 44 37', 'M32 54Q52 54 43 38'] as const,
      over: 'head',
      face: 'cry',
      marks: 'tears',
      isFurther,
    })),
    gestureMs: 300,
    beatMs: 600,
    squash: 0.05,
  },
}

export function gestures(emote: Emote): readonly Gesture[] {
  return animations[emote].gestures
}

/**
 * What an avatar looks like after a time, and how it moves as a whole. If nothing should repeat,
 * it stays in the first picture, which is enough to know the emote (ANI-5).
 */
export function animate(emote: Emote, ms: number) {
  if (appMotion.isReduced) return { gesture: 0, hop: 0, lean: 0, stretch: 1 }
  const { gestures, gestureMs, beatMs, hop = 0, lean = 0, squash = 0 } = animations[emote]
  const beat = Math.abs(Math.sin((Math.PI * ms) / beatMs))
  return {
    gesture: Math.floor(ms / gestureMs) % gestures.length,
    hop: hop * beat,
    // To the other side with every beat
    lean: lean * Math.sin((Math.PI * ms) / beatMs),
    stretch: 1 - squash * beat,
  }
}
