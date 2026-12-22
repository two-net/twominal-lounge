/** The settings that the service sends to its apps. See `src/live.rs`. */
export interface AppSettings {
  voice: { full_volume_tiles: number; range_tiles: number }
  share: { fade_seconds: number }
}

type ServiceMessage =
  | { type: 'welcome'; username: string; settings: AppSettings }
  | { type: 'signed_out' }
  | { type: 'entered_elsewhere' }

type Status =
  | 'connecting'
  | 'connected'
  | 'disconnected'
  | 'insecure'
  | 'signed_out'
  /**
   * The account is in the lounge on another device. Only the user may connect
   * again, or two devices would keep taking the visit from each other (ACC-7).
   */
  | 'entered_elsewhere'

/** The live connection to the service. */
class Live {
  status = $state<Status>('connecting')
  /** Set from the first time the app is connected. */
  username = $state('')
  /** Set from the first time the app is connected. */
  settings = $state.raw<AppSettings>()
  /** The connection in use. Older ones have nothing to say any more. */
  #socket: WebSocket | undefined

  connect() {
    // Browsers call https pages secure, and pages from this computer. On any
    // other page, everything sent could be read on the way (SEC-1).
    if (!window.isSecureContext) {
      this.status = 'insecure'
      return
    }

    this.status = 'connecting'
    // The address has no scheme on purpose: from an https page, the browser
    // then always makes an encrypted connection.
    const socket = new WebSocket('/live')
    this.#socket = socket
    socket.addEventListener('message', (event: MessageEvent<string>) => {
      this.#receive(JSON.parse(event.data) as ServiceMessage)
    })
    // This also follows every failed attempt to connect.
    socket.addEventListener('close', () => {
      if (this.#socket === socket) this.status = 'disconnected'
    })
  }

  #receive(message: ServiceMessage) {
    switch (message.type) {
      case 'welcome':
        this.username = message.username
        this.settings = message.settings
        this.status = 'connected'
        break
      case 'signed_out':
      case 'entered_elsewhere':
        // The service hangs up now, which is not a problem to report.
        this.#socket = undefined
        this.status = message.type
        break
    }
  }
}

export const live = new Live()
