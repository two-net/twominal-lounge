import { invoke } from '@tauri-apps/api/core'
import { isDesktop } from './elsewhere.svelte'
import type { Action, Marked } from './marks.svelte'

/**
 * The overlay is a page of its own, see `OverlayPage.svelte`, in a window that the desktop app
 * keeps on top of the shared screen. It has no connection to the service. Both pages talk on a
 * channel with this name, which does not leave the app.
 */
export const CHANNEL = 'overlay'

/** What the overlay hears from this page. */
export type ToOverlay =
  /** The first one, as soon as the overlay listens. */
  | { type: 'welcome'; username: string; fadeSeconds: number }
  /** What the service says about the share of the user. */
  | { type: 'marks'; news: Marked }
  /** Whether the user draws now, or uses the apps underneath. */
  | { type: 'drawing'; isOn: boolean }

/** What this page hears from the overlay. */
export type FromOverlay =
  | { type: 'ready' }
  /** For the service. */
  | { type: 'mark'; action: Action }
  | { type: 'stop_drawing' }

/** How long the overlay can take. Without it, there is a preview. */
const PATIENCE_MS = 5000

/** What this needs from the live connection. */
interface Surroundings {
  /** Tells the service what the user does on their own share. */
  send: (action: Action) => void
  /** The name of the user. */
  username: () => string
  /** How long a finished line stays (CUR-5). */
  fadeSeconds: () => number
}

/** The cursors and lines on top of the real screen while the user shares it (CUR-8). */
export class ShareOverlay {
  /** Always off in browsers, because a web page cannot draw over other windows (CUR-9). */
  isOpen = $state(false)
  /** Whether the user draws on the screen, and does not reach the apps underneath (CUR-4). */
  isDrawing = $state(false)
  #channel: BroadcastChannel | undefined
  #surroundings: Surroundings

  constructor(surroundings: Surroundings) {
    this.#surroundings = surroundings
  }

  /**
   * Opens on top of what the track with this name shows. If that does not work, there is just no
   * overlay. Returns after it can take the first marks.
   */
  async open(name: string) {
    this.close()
    if (!isDesktop) return
    const channel = new BroadcastChannel(CHANNEL)
    this.#channel = channel
    const isReady = new Promise<boolean>((resolve) => {
      channel.onmessage = ({ data }: MessageEvent<FromOverlay>) => {
        if (data.type === 'ready') resolve(true)
        else if (data.type === 'mark') this.#surroundings.send(data.action)
        else this.setDrawing(false)
      }
      setTimeout(() => resolve(false), PATIENCE_MS)
    })
    let isOpen = false
    try {
      await invoke('open_overlay', { name })
      isOpen = await isReady
    } catch {
      // It is not known what is shared.
    }
    // The share is over by now.
    if (channel !== this.#channel) return
    if (!isOpen) return this.close()
    this.#tell({
      type: 'welcome',
      username: this.#surroundings.username(),
      fadeSeconds: this.#surroundings.fadeSeconds(),
    })
    this.isOpen = true
  }

  close() {
    if (!this.#channel) return
    this.#channel.close()
    this.#channel = undefined
    this.isOpen = this.isDrawing = false
    // It only fails if the app is closing.
    invoke('close_overlay').catch(() => {})
  }

  /** Takes the latest news about the share of the user. */
  receive(news: Marked) {
    if (this.isOpen) this.#tell({ type: 'marks', news })
  }

  /** Lets the user draw on the screen, or use it as before. */
  setDrawing(isOn: boolean) {
    if (!this.isOpen || isOn === this.isDrawing) return
    this.isDrawing = isOn
    this.#tell({ type: 'drawing', isOn })
    invoke('set_drawing', { isOn }).catch(() => (this.isDrawing = false))
  }

  #tell(message: ToOverlay) {
    this.#channel?.postMessage(message)
  }
}
