import { SvelteMap } from 'svelte/reactivity'
import { meetingRoom, type Tile } from './map'

/** What the service says about voice. See `src/live.rs`. */
export interface VoiceSettings {
  full_volume_tiles: number
  range_tiles: number
  max_people: number
  /** How many voices this app can receive at once. */
  slots: number
}

/** Someone who the user is connected to, and which of the voices is theirs (VOC-2). */
export interface Connection {
  username: string
  slot: number
}

/** How loud the user wants to hear someone (VOC-8). */
export interface PersonalVolume {
  /** From 0 to 1. */
  level: number
  isMuted: boolean
}

/** What this needs from the live connection. */
interface Surroundings {
  /** Sends an offer to the service, which answers with {@link Voice.accept}. */
  offer: (offer: string) => void
  /** Where the user is on the screen, and the tile they are on. */
  me: () => (Tile & { tile: Tile }) | undefined
  other: (username: string) => (Tile & { tile: Tile }) | undefined
}

/** How long to wait before another try. The service ignores those that come too soon. */
const RETRY_MS = 2000

/** How long a connection can take, or be interrupted, before there is a new one. */
const PATIENCE_MS = 10_000

const NORMAL: PersonalVolume = { level: 1, isMuted: false }

/**
 * The voices of those who the user is connected to, and the microphone.
 *
 * There is one WebRTC connection to the service for the whole visit. The service decides
 * who is connected, and what is in each slot. This only sets how loud it is.
 */
export class Voice {
  /** Everyone who the user is connected to. */
  connections = $state.raw<Connection[]>([])
  /** The microphone is muted on every arrival (VOC-5). */
  isMuted = $state(true)
  /** Whether the browser is asking the user for the microphone. */
  isAsking = $state(false)
  /** Whether voices cannot get through now, although they should. */
  isInterrupted = $state(false)
  /** Whether the browser does not play any sound until the user does something. */
  isBlocked = $state(false)
  /** What the user should know about the microphone. */
  notice = $state('')
  /** Kept until the page is closed, also for those who leave and come back. */
  #volumes = new SvelteMap<string, PersonalVolume>()
  #surroundings: Surroundings
  #settings: VoiceSettings | undefined
  #link: RTCPeerConnection | undefined
  #sender: RTCRtpSender | undefined
  /**
   * One for each slot. The browser can only take a voice out of what the microphone picks
   * up if a plain element plays it (VOC-11).
   */
  #speakers: HTMLAudioElement[] = []
  #timer: ReturnType<typeof setTimeout> | undefined
  #microphone: MediaStreamTrack | undefined
  /** Changes when an answer about the microphone comes too late to be of use. */
  #request = 0

  constructor(surroundings: Surroundings) {
    this.#surroundings = surroundings
  }

  /** Starts at the beginning of a visit. */
  open(settings: VoiceSettings) {
    this.close()
    this.#settings = settings
    this.#connect()
  }

  /** Ends everything at the end of a visit, and lets go of the microphone. */
  close() {
    this.#settings = undefined
    this.#disconnect()
    this.mute()
    this.#microphone?.stop()
    this.#microphone = undefined
    this.connections = []
    this.isInterrupted = this.isBlocked = false
    this.notice = ''
  }

  /** Takes the answer of the service to the last offer. */
  async accept(answer: string) {
    const link = this.#link
    try {
      await link?.setRemoteDescription({ type: 'answer', sdp: answer })
    } catch {
      if (link === this.#link) this.#retry(RETRY_MS)
    }
  }

  /** Takes the latest news from the service about who the user is connected to. */
  setConnections(connections: Connection[]) {
    this.connections = connections
    this.updateVolumes()
  }

  /** Mutes or unmutes the microphone. The browser asks the user the first time. */
  async toggleMicrophone() {
    if (!this.isMuted) return this.mute()
    if (this.isAsking) return
    this.notice = ''
    if (this.#microphone?.readyState !== 'live') {
      const request = ++this.#request
      this.isAsking = true
      const track = await this.#askForMicrophone()
      // The visit has ended in the meantime, or the user is away.
      if (request !== this.#request) return track?.stop()
      this.isAsking = false
      if (!track) return
      this.#microphone = track
    }
    this.#microphone!.enabled = true
    this.isMuted = false
    this.#send(this.#microphone!)
  }

  /** From here on, nothing from the microphone leaves this computer. */
  mute(notice = '') {
    this.#request++
    this.isAsking = false
    if (this.isMuted) return
    this.isMuted = true
    this.notice = notice
    if (this.#microphone) this.#microphone.enabled = false
    this.#send(null)
  }

  /**
   * Plays the voices if the browser has not let them play so far. Call this whenever the
   * user does something, because browsers wait for that.
   */
  unblock() {
    if (this.isBlocked) this.#play()
  }

  /** How loud the user wants to hear someone. */
  volumeOf(username: string): PersonalVolume {
    return this.#volumes.get(username) ?? NORMAL
  }

  /** Changes that, only for this user. */
  setVolume(username: string, change: Partial<PersonalVolume>) {
    this.#volumes.set(username, { ...this.volumeOf(username), ...change })
    this.updateVolumes()
  }

  /**
   * Makes everyone as loud as they are near (VOC-3). Call this whenever someone moves on
   * the screen, and for each piece of news while the page does not show.
   */
  updateVolumes() {
    for (const [slot, speaker] of this.#speakers.entries()) {
      // Whoever comes next into an empty slot is not heard before the app knows who it is.
      const person = this.connections.find((connection) => connection.slot === slot)
      const volume = person ? this.#loudness(person.username) : 0
      if (speaker.volume !== volume) speaker.volume = volume
    }
  }

  #loudness(username: string): number {
    const { level, isMuted } = this.volumeOf(username)
    const me = this.#surroundings.me()
    const other = this.#surroundings.other(username)
    if (isMuted || !me || !other || !this.#settings) return 0
    // Everyone who is connected to someone in a meeting room is in there too.
    if (meetingRoom(me.tile)) return level
    // Nothing glides while the page does not show.
    const [from, to] = document.hidden ? [me.tile, other.tile] : [me, other]
    const distance = Math.hypot(from.x - to.x, from.y - to.y)
    const { full_volume_tiles: full, range_tiles: range } = this.#settings
    if (distance <= full) return level
    return level * Math.max(0, (range - distance) / (range - full))
  }

  async #connect() {
    this.#disconnect()
    if (!this.#settings) return
    // The service has an address that everyone can reach, so nobody else has to help
    // (VOC-12).
    const link = new RTCPeerConnection({ bundlePolicy: 'max-bundle' })
    this.#link = link
    // The service counts the slots in this order.
    this.#sender = link.addTransceiver('audio', { direction: 'sendonly' }).sender
    this.#speakers = Array.from({ length: this.#settings.slots }, () => {
      const { receiver } = link.addTransceiver('audio', { direction: 'recvonly' })
      const speaker = new Audio()
      speaker.volume = 0
      speaker.srcObject = new MediaStream([receiver.track])
      // Some browsers let a silent element play, and only stop it when it gets louder.
      speaker.addEventListener('pause', () => {
        if (this.#speakers.includes(speaker)) this.isBlocked = true
      })
      return speaker
    })
    this.updateVolumes()
    this.#play()
    if (!this.isMuted) this.#send(this.#microphone!)

    link.addEventListener('connectionstatechange', () => {
      if (link !== this.#link) return
      if (link.connectionState === 'connected') {
        clearTimeout(this.#timer)
        this.isInterrupted = false
      } else if (link.connectionState === 'disconnected') {
        // It often comes back by itself.
        this.isInterrupted = true
        this.#retry(PATIENCE_MS)
      } else if (link.connectionState === 'failed') {
        this.#retry(RETRY_MS)
      }
    })
    this.#timer = setTimeout(() => this.#retry(0), PATIENCE_MS)
    try {
      await link.setLocalDescription()
      if (link === this.#link) this.#surroundings.offer(link.localDescription!.sdp)
    } catch {
      if (link === this.#link) this.#retry(RETRY_MS)
    }
  }

  #disconnect() {
    clearTimeout(this.#timer)
    this.#link?.close()
    this.#link = this.#sender = undefined
    for (const speaker of this.#speakers) speaker.srcObject = null
    this.#speakers = []
  }

  /** Makes a new connection after a while, unless this one works again by then. */
  #retry(wait: number) {
    this.isInterrupted = true
    clearTimeout(this.#timer)
    this.#timer = setTimeout(() => this.#connect(), wait)
  }

  #send(track: MediaStreamTrack | null) {
    // It only fails if the connection is closed, and the next one starts with the track.
    this.#sender?.replaceTrack(track).catch(() => {})
  }

  #play() {
    this.isBlocked = false
    for (const speaker of this.#speakers) {
      speaker.play().catch((error: DOMException) => {
        // Everything else only means that the connection was closed.
        const isCurrent = this.#speakers.includes(speaker)
        if (isCurrent && error.name === 'NotAllowedError') this.isBlocked = true
      })
    }
  }

  async #askForMicrophone(): Promise<MediaStreamTrack | undefined> {
    try {
      const stream = await navigator.mediaDevices.getUserMedia({
        audio: { echoCancellation: true, noiseSuppression: true, autoGainControl: true },
      })
      const track = stream.getAudioTracks()[0]!
      track.addEventListener('ended', () => {
        if (track === this.#microphone) this.mute('Your microphone was disconnected.')
      })
      return track
    } catch (error) {
      const { name } = error as DOMException
      if (name === 'NotAllowedError') {
        this.notice =
          'The browser does not let the lounge use your microphone. Allow it for this page in the browser, and then unmute again. You can hear others without it.'
      } else if (name === 'NotFoundError') {
        this.notice = 'No microphone was found. You can hear others without one.'
      } else {
        this.notice = 'Your microphone does not work now. Another app may be using it.'
      }
      return undefined
    }
  }
}
