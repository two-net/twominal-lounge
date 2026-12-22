import { devices } from './devices.svelte'

/** The notes of the test sound, in hertz, and how long after each other they start. */
const NOTES = [523.25, 659.25, 783.99]
const GAP_SECONDS = 0.18
const NOTE_SECONDS = 0.6

/**
 * Plays a short sound to test the speaker, and waits until it is over. It comes out of the
 * same kind of player as the voices, so whoever hears it will hear those too.
 */
export async function chime() {
  const context = new AudioContext()
  const output = context.createMediaStreamDestination()
  const player = new Audio()
  player.srcObject = output.stream
  try {
    await devices.speaker.add(player)
    await player.play()
    // The first moment of a sound can get lost while the speaker wakes up.
    const start = context.currentTime + 0.2
    const notes = NOTES.map((frequency, index) => {
      const at = start + index * GAP_SECONDS
      const note = new OscillatorNode(context, { frequency })
      const loudness = new GainNode(context, { gain: 0 })
      // Without a rise and a fall, each note would begin and end with a click.
      loudness.gain.setValueAtTime(0, at)
      loudness.gain.linearRampToValueAtTime(0.25, at + 0.02)
      loudness.gain.exponentialRampToValueAtTime(0.001, at + NOTE_SECONDS)
      note.connect(loudness).connect(output)
      note.start(at)
      note.stop(at + NOTE_SECONDS)
      return note
    })
    await new Promise((resolve) => notes.at(-1)!.addEventListener('ended', resolve))
  } finally {
    devices.speaker.remove(player)
    player.srcObject = null
    context.close()
  }
}
