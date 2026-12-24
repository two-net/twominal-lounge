import { devices } from './devices.svelte'

/** A part of a sound that the app makes by itself. */
export interface Note {
  /** In hertz. */
  frequency: number
  /** What the frequency has become at the end, if it changes. */
  to?: number
  /** When it begins, in seconds after the sound does. */
  at?: number
  seconds: number
  /** From 0 to 1. */
  loudness: number
  shape?: OscillatorType
}

/** The longest time that a note takes to become as loud as it should be. */
const RISE_SECONDS = 0.02

/**
 * Plays notes on the speaker that the user has chosen. They come out of the same kind of player
 * as the voices. So whoever hears them will hear those too, and the browser can take them out of
 * what the microphone picks up (VOC-11).
 */
export class Output {
  #context = new AudioContext()
  #notes = this.#context.createMediaStreamDestination()
  #player = new Audio()

  constructor() {
    this.#player.srcObject = this.#notes.stream
  }

  /**
   * Gets ready to play, which does nothing if it is already. It fails or takes until later if the
   * browser waits for the user to do something.
   */
  async open() {
    await devices.speaker.add(this.#player)
    await Promise.all([this.#context.resume(), this.#player.play()])
  }

  /** Plays notes after a few seconds, and waits until they are over. The volume goes from 0 to 1. */
  async play(notes: readonly Note[], volume: number, delay = 0) {
    this.#player.volume = volume
    const start = this.#context.currentTime + delay
    await Promise.all(notes.map((note) => this.#play(note, start)))
  }

  close() {
    devices.speaker.remove(this.#player)
    this.#player.srcObject = null
    this.#context.close()
  }

  #play(note: Note, start: number): Promise<unknown> {
    const { frequency, to = frequency, seconds, shape: type = 'sine' } = note
    const from = start + (note.at ?? 0)
    const end = from + seconds
    const tone = new OscillatorNode(this.#context, { frequency, type })
    tone.frequency.setValueAtTime(frequency, from)
    tone.frequency.exponentialRampToValueAtTime(to, end)
    const loudness = new GainNode(this.#context, { gain: 0 })
    // Without a rise and a fall, each note would begin and end with a click.
    loudness.gain.setValueAtTime(0, from)
    loudness.gain.linearRampToValueAtTime(note.loudness, from + Math.min(RISE_SECONDS, seconds / 10))
    loudness.gain.exponentialRampToValueAtTime(0.001, end)
    tone.connect(loudness).connect(this.#notes)
    tone.start(from)
    tone.stop(end)
    return new Promise((resolve) => tone.addEventListener('ended', resolve))
  }
}
