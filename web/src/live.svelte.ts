/** The settings that the service sends to its apps. See `src/live.rs`. */
export interface AppSettings {
  voice: { full_volume_tiles: number; range_tiles: number }
  share: { fade_seconds: number }
}

type ServiceMessage = { type: 'welcome'; settings: AppSettings }

type Status = 'connecting' | 'connected' | 'disconnected' | 'insecure'

/** The live connection to the service. */
class Live {
  status = $state<Status>('connecting')
  /** Set from the first time the app is connected. */
  settings = $state.raw<AppSettings>()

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
    socket.addEventListener('message', (event: MessageEvent<string>) => {
      this.#receive(JSON.parse(event.data) as ServiceMessage)
    })
    // This also follows every failed attempt to connect.
    socket.addEventListener('close', () => {
      this.status = 'disconnected'
    })
  }

  #receive(message: ServiceMessage) {
    switch (message.type) {
      case 'welcome':
        this.settings = message.settings
        this.status = 'connected'
        break
    }
  }
}

export const live = new Live()
