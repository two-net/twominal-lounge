import { Output } from './sound'
import { appVolumes } from './volumes.svelte'

/** The test sound: three notes, one after the other. */
const NOTES = [523.25, 659.25, 783.99].map((frequency, index) => {
  return { frequency, at: index * 0.18, seconds: 0.6, loudness: 0.25 }
})

/**
 * Plays a short sound to test the speaker, and waits until it is over. It is as loud as the user
 * wants to hear voices.
 */
export async function chime() {
  const output = new Output()
  try {
    await output.open()
    // The first moment of a sound can get lost while the speaker wakes up.
    await output.play(NOTES, appVolumes.current.voice / 100, 0.2)
  } finally {
    output.close()
  }
}
