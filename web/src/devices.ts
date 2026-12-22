type Device = 'microphone' | 'camera'

/** What the lounge wants from each device, which the browser follows if it can. */
const wishes: Record<Device, MediaStreamConstraints> = {
  // Takes out echo and steady background noise (VOC-11)
  microphone: { audio: { echoCancellation: true, noiseSuppression: true, autoGainControl: true } },
  // As large as a tile on a sharp screen. Every tile that a user sees comes at this size.
  camera: { video: { width: 320, height: 180, frameRate: { ideal: 15, max: 30 } } },
}

/** What is the same without a device, and what to do once the browser allows it. */
const texts: Record<Device, { without: string; again: string }> = {
  microphone: { without: 'You can hear others', again: 'unmute' },
  camera: { without: 'Everything else works', again: 'turn it on' },
}

/**
 * Turns on the microphone or the camera. The browser may ask the user first. If it does not
 * work, this says why, and what the user can do about it (VOC-10).
 */
export async function open(
  device: Device,
): Promise<{ track: MediaStreamTrack; problem?: undefined } | { track?: undefined; problem: string }> {
  try {
    const stream = await navigator.mediaDevices.getUserMedia(wishes[device])
    return { track: stream.getTracks()[0]! }
  } catch (error) {
    const { name } = error as DOMException
    const { without, again } = texts[device]
    if (name === 'NotAllowedError') {
      return {
        problem: `The browser does not let the lounge use your ${device}. Allow it for this page in the browser, and then ${again} again. ${without} without it.`,
      }
    }
    if (name === 'NotFoundError') {
      return { problem: `No ${device} was found. ${without} without one.` }
    }
    return { problem: `Your ${device} does not work now. Another app may be using it.` }
  }
}
