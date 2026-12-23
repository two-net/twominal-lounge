import { invoke } from '@tauri-apps/api/core'
import { isDesktop } from './elsewhere.svelte'
import PictureWorker from './pictures.worker?worker'

/** A screen, a window or a browser tab that the user shares (SHR-1). */
export interface Screen {
  /** This ends when the user stops the share outside of the app, or closes the window. */
  track: MediaStreamTrack
  /** Which of them it is, as `displaySurface` in browsers. Not every browser tells. */
  surface: string | undefined
  /** With this, `desktop/src/overlay.rs` can find it. In browsers, it means nothing. */
  name: string
  stop: () => void
}

/** Lets the user choose what to share. Throws the same errors as `getDisplayMedia`. */
export async function chooseScreen(wishes: MediaTrackConstraints): Promise<Screen> {
  if (isDesktop && navigator.userAgent.includes('Mac OS X')) return chooseOnMac()
  const stream = await navigator.mediaDevices.getDisplayMedia({ video: wishes, audio: false })
  const track = stream.getVideoTracks()[0]!
  const { displaySurface: surface } = track.getSettings()
  return { track, surface, name: track.label, stop: () => track.stop() }
}

/**
 * In the desktop app on a Mac, `getDisplayMedia` does not tell which window the user has chosen,
 * and then nothing could follow it. So the app takes the pictures, see `desktop/src/capture.rs`,
 * and this turns them into a track.
 */
async function chooseOnMac(): Promise<Screen> {
  const failure = () => new DOMException('The system gives no pictures', 'NotReadableError')
  const name = await invoke<string | null>('choose_source').catch(() => {
    throw failure()
  })
  if (!name) throw new DOMException('The user does not want to', 'NotAllowedError')

  const worker = new PictureWorker()
  const track = await new Promise<MediaStreamTrack>((resolve) => {
    worker.onmessage = ({ data }: MessageEvent<MediaStreamTrack>) => resolve(data)
  })
  let isOver = false
  const stop = () => {
    if (isOver) return
    isOver = true
    track.stop()
    worker.terminate()
    invoke('stop_capture').catch(() => {})
  }
  /** Passes on the next picture. Returns whether there was one, or nothing has changed. */
  const pass = async () => {
    const picture = await invoke<ArrayBuffer>('next_picture')
    if (isOver || !(picture instanceof ArrayBuffer) || !picture.byteLength) return false
    worker.postMessage(picture, [picture])
    return true
  }
  const passAll = async () => {
    while (await pass().catch(() => false));
    if (isOver) return
    stop()
    // Browsers only tell this if they end a track by themselves.
    track.dispatchEvent(new Event('ended'))
  }
  if (!(await pass().catch(() => false))) {
    stop()
    throw failure()
  }
  passAll()
  const surface = name.startsWith('screen') ? 'monitor' : 'window'
  return { track, surface, name, stop }
}
