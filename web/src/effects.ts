import { Output, type Note } from './sound'
import { appVolumes } from './volumes.svelte'

/**
 * The sounds for what happens to the user. There are none for others, or a full lounge would
 * never be quiet.
 */
const sounds = {
  /** The user has hit someone, or a dummy. */
  hit: [
    { frequency: 220, to: 90, seconds: 0.12, loudness: 0.5, shape: 'triangle' },
    { frequency: 900, to: 300, seconds: 0.04, loudness: 0.12, shape: 'square' },
  ],
  /** Someone has hit the user. */
  hurt: [{ frequency: 150, to: 55, seconds: 0.2, loudness: 0.35, shape: 'sawtooth' }],
  /** The user has knocked someone out, or the other way round. */
  knockout: [
    { frequency: 392, to: 370, seconds: 0.16, loudness: 0.35, shape: 'triangle' },
    { frequency: 294, to: 277, at: 0.13, seconds: 0.16, loudness: 0.35, shape: 'triangle' },
    { frequency: 196, to: 98, at: 0.26, seconds: 0.4, loudness: 0.4, shape: 'triangle' },
  ],
  /** The user has beaten a dummy. */
  beaten: [
    { frequency: 220, to: 90, seconds: 0.12, loudness: 0.5, shape: 'triangle' },
    { frequency: 587.33, at: 0.08, seconds: 0.14, loudness: 0.25, shape: 'triangle' },
    { frequency: 880, at: 0.16, seconds: 0.25, loudness: 0.25, shape: 'triangle' },
  ],
  /** The user has reached a level. */
  level_up: [
    { frequency: 523.25, seconds: 0.3, loudness: 0.25, shape: 'triangle' },
    { frequency: 659.25, at: 0.1, seconds: 0.3, loudness: 0.25, shape: 'triangle' },
    { frequency: 783.99, at: 0.2, seconds: 0.3, loudness: 0.25, shape: 'triangle' },
    { frequency: 1046.5, at: 0.3, seconds: 0.6, loudness: 0.3, shape: 'triangle' },
  ],
  /** Someone knocks on the door of the meeting room that the user is in. */
  knock: [0, 0.16, 0.32].map((at): Note => {
    return { frequency: 240, to: 110, at, seconds: 0.1, loudness: 0.6, shape: 'triangle' }
  }),
} satisfies Record<string, readonly Note[]>

export type Effect = keyof typeof sounds

/** The shortest time between two of the same. Many people can hit someone at once. */
const GAP_MS = 100

/** A sound that is later than this would seem to be about something else. */
const LATE_MS = 250

class Effects {
  /** There is none before the first sound, because browsers wait until the user does something. */
  #output: Output | undefined
  #playedAt = new Map<Effect, number>()

  /** Plays a sound as loud as the user wants it now. */
  async play(effect: Effect) {
    const now = performance.now()
    if (!appVolumes.current.effects) return
    if (now - (this.#playedAt.get(effect) ?? -Infinity) < GAP_MS) return
    this.#playedAt.set(effect, now)
    try {
      this.#output ??= new Output()
      await this.#output.open()
    } catch {
      // The browser does not allow it yet. The next one tries again.
      return
    }
    if (performance.now() - now > LATE_MS) return
    await this.#output.play(sounds[effect], appVolumes.current.effects / 100)
  }
}

export const effects = new Effects()
