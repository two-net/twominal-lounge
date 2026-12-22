import { SvelteSet } from 'svelte/reactivity'

/**
 * Sound above this level is speech, where 1 is the loudest possible sound. These are the
 * 50 decibels below it that `src/relay.rs` has too.
 */
export const SPEECH_LEVEL = 10 ** (-50 / 20)

/** How long someone goes on speaking without a sound, or it would stop between two words. */
const PAUSE_MS = 300

/** How long each bar of the marker takes to go up and down. */
const BAR_MS = [900, 700, 1100]

/** Who is speaking (VOC-7). */
export class Speaking {
  /** Everyone who is speaking now, by username. */
  usernames = new SvelteSet<string>()
  #heardAt = new Map<string, number>()

  /** Takes in how loud everyone is at this moment. Call this many times a second. */
  update(levels: Iterable<[username: string, level: number]>, now: number) {
    for (const [username, level] of levels) {
      if (level > SPEECH_LEVEL) this.#heardAt.set(username, now)
    }
    for (const [username, heardAt] of this.#heardAt) {
      if (now - heardAt <= PAUSE_MS) {
        this.usernames.add(username)
      } else {
        this.usernames.delete(username)
        this.#heardAt.delete(username)
      }
    }
  }
}

/** Finds out how loud a voice is that comes from the service. */
export class VoiceLevel {
  #receiver: RTCRtpReceiver
  #lastPacket: number | undefined

  constructor(receiver: RTCRtpReceiver) {
    this.#receiver = receiver
  }

  /** From 0 to 1, or 0 if nothing has come since the last time. */
  read(): number {
    const [latest] = this.#receiver.getSynchronizationSources()
    // Browsers keep the last packet for a while after someone has muted the microphone.
    if (!latest || latest.rtpTimestamp === this.#lastPacket) return 0
    this.#lastPacket = latest.rtpTimestamp
    return latest.audioLevel ?? 0
  }
}

/** Finds out how loud the microphone of the user is. */
export class MicrophoneLevel {
  #context = new AudioContext()
  #analyser = this.#context.createAnalyser()
  #samples: Float32Array<ArrayBuffer>

  constructor(microphone: MediaStreamTrack) {
    // About 40 ms, so that nothing is missed between two times.
    this.#analyser.fftSize = 2048
    this.#samples = new Float32Array(this.#analyser.fftSize)
    this.#context.createMediaStreamSource(new MediaStream([microphone])).connect(this.#analyser)
  }

  /** From 0 to 1. */
  read(): number {
    this.#analyser.getFloatTimeDomainData(this.#samples)
    let sum = 0
    for (const sample of this.#samples) sum += sample * sample
    return Math.sqrt(sum / this.#samples.length)
  }

  close() {
    this.#context.close()
  }
}

const reducedMotion = matchMedia('(prefers-reduced-motion: reduce)')

/**
 * Draws the marker of someone who is speaking, with its lower edge in the middle at `x`, `y`.
 * `SpeakingMarker` looks the same on a tile.
 */
export function drawSpeaking(
  context: CanvasRenderingContext2D,
  x: number,
  y: number,
  size: number,
  now: number,
) {
  const [width, height] = [size * 1.7, size * 1.4]
  context.fillStyle = 'rgb(33 28 43 / 0.82)'
  context.beginPath()
  context.roundRect(x - width / 2, y - height, width, height, size * 0.45)
  context.fill()
  context.fillStyle = '#7be0a4'
  context.beginPath()
  for (const [index, ms] of BAR_MS.entries()) {
    // Only the shape says it if nothing should move (ANI-5).
    const wave = reducedMotion.matches ? [0, 1, 0][index]! : Math.sin((now / ms) * 2 * Math.PI)
    const bar = size * (0.6 + 0.3 * wave)
    const left = x + (index - 1) * size * 0.4 - size * 0.12
    context.roundRect(left, y - (height + bar) / 2, size * 0.24, bar, size * 0.12)
  }
  context.fill()
}
