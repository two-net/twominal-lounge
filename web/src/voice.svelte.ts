import { SvelteMap } from 'svelte/reactivity'
import { devices, type Opened } from './devices.svelte'
import { meetingRoom, type Tile } from './map'
import type { ShareOverlay } from './overlay.svelte'
import { explainShare } from './permissions'
import { chooseScreen, type Screen } from './screen'
import { MicrophoneLevel, Speaking, VoiceLevel } from './speaking'
import { appVolumes } from './volumes.svelte'

/** What the service says about voice. See `src/live.rs`. */
export interface VoiceSettings {
  full_volume_tiles: number
  range_tiles: number
  max_people: number
  /** How many voices this app can receive at once, how many videos and how many shares. */
  slots: number
}

/**
 * Someone who the user is connected to, and which of the voices, videos and shares is theirs
 * (VOC-2).
 */
export interface Connection {
  username: string
  slot: number
  has_camera: boolean
  has_share: boolean
}

/** How loud the user wants to hear someone (VOC-8). */
export interface PersonalVolume {
  /** From 0 to 1. */
  level: number
  isMuted: boolean
}

/** Which key for push to talk: the one in the app, or the one for other apps (PTT-7). */
type Key = 'key' | 'key_elsewhere'

/** What this needs from the live connection. */
interface Surroundings {
  /** Sends an offer to the service, which answers with {@link Voice.accept}. */
  offer: (offer: string) => void
  /** Tells the service whether the camera is on. */
  setCamera: (isOn: boolean) => void
  /** Tells the service whether the user shares something. */
  setShare: (isOn: boolean) => void
  /** Shows the marks on the real screen, if this app can do that (CUR-8). */
  overlay: ShareOverlay
  /** Tells the service whose share the user sees large, because only that one comes sharp. */
  enlarge: (username: string) => void
  /** The name of the user. */
  username: () => string
  /** Where the user is on the screen, and the tile they are on. */
  me: () => (Tile & { tile: Tile }) | undefined
  other: (username: string) => (Tile & { tile: Tile }) | undefined
}

/** How long to wait before another try. The service ignores those that come too soon. */
const RETRY_MS = 2000

/** How long a connection can take, or be interrupted, before there is a new one. */
const PATIENCE_MS = 10_000

/** How long sound carries on after the key is released, or it would cut off words (PTT-5). */
const LAST_WORD_MS = 200

/** How often to look who is speaking. */
const SPEAKING_MS = 50

/**
 * Everyone nearby gets this much, so it has to be little. `src/relay.rs` allows four times
 * as much, and `OPERATING.md` says what it adds up to.
 */
const CAMERA_LIMITS: RTCRtpEncodingParameters = { maxBitrate: 200_000, maxFramerate: 15 }

/**
 * What the user shares (SHR-5). Browsers only make it smaller, and never cut anything off. They
 * do not send more pictures than there are changes.
 */
const SHARE_WISHES: MediaTrackConstraints = {
  width: { max: 1920 },
  height: { max: 1080 },
  frameRate: { max: 15 },
}

/** For the one share that a viewer sees large. `src/relay.rs` counts on this too. */
const SHARE_LIMITS: RTCRtpEncodingParameters = { maxBitrate: 3_000_000, maxFramerate: 15 }

/**
 * For all others, which are only thumbnails (SHR-2). They have as many pictures as the large one,
 * because Chrome sometimes uses the lower of both limits for the screen itself. The factor is the
 * same for all shares, because Safari does not know their size at first.
 */
const SMALL_SHARE_LIMITS: RTCRtpEncodingParameters = {
  maxBitrate: 150_000,
  maxFramerate: 15,
  scaleResolutionDownBy: 5,
}

const NORMAL: PersonalVolume = { level: 1, isMuted: false }

/**
 * The voices, videos and shares of those who the user is connected to, the microphone, the
 * camera and what the user shares.
 *
 * There is one WebRTC connection to the service for the whole visit. The service decides
 * who is connected, and what is in each slot. This only sets how loud it is.
 */
export class Voice {
  /** Everyone who the user is connected to. */
  connections = $state.raw<Connection[]>([])
  /** The microphone is muted on every arrival (VOC-5), and until the user holds the key. */
  isMuted = $state(true)
  /**
   * Whether the user is only heard while they hold a key (PTT-3). Off by default (PTT-1). Change
   * it with {@link setPushToTalk}.
   */
  isPushToTalk = $state(false)
  /** Whether the browser is asking the user for the microphone. */
  isAsking = $state(false)
  /** Whether voices cannot get through now, although they should. */
  isInterrupted = $state(false)
  /** Whether the browser does not play any sound until the user does something. */
  isBlocked = $state(false)
  /** What the user should know about the microphone. */
  notice = $state('')
  /**
   * Until when an admin has muted the user for everyone, if they have (MOD-4). The microphone stays
   * off until then, because the service would not pass on anything. Change it with
   * {@link setMutedUntil}.
   */
  mutedUntil = $state<string>()
  /** What the camera shows. It is off on every arrival, and there is none then (VOC-5). */
  camera = $state.raw<MediaStream>()
  /** Whether the browser is asking the user for the camera. */
  isAskingForCamera = $state(false)
  /** What the user should know about the camera. */
  cameraNotice = $state('')
  /** The video in each slot. */
  pictures = $state.raw<MediaStream[]>([])
  /** What the user shares now (SHR-1). Nothing is shared on arrival. */
  share = $state.raw<Screen>()
  /** Whether the browser is asking the user what to share. */
  isAskingForShare = $state(false)
  /** What the user should know about sharing. */
  shareNotice = $state('')
  /** The share in each slot. */
  sharePictures = $state.raw<MediaStream[]>([])
  /** Whose share the user sees large, which can be their own. The others are thumbnails (SHR-2). */
  largeShare = $state<string>()
  /** Kept until the page is closed, also for those who leave and come back. */
  #volumes = new SvelteMap<string, PersonalVolume>()
  #surroundings: Surroundings
  #settings: VoiceSettings | undefined
  #link: RTCPeerConnection | undefined
  #microphoneSender: RTCRtpSender | undefined
  #cameraSender: RTCRtpSender | undefined
  /** The sharp one and the small one. */
  #shareSenders: RTCRtpSender[] = []
  /**
   * The same picture as in {@link share}, for the small one. If both had the same track, Chrome
   * would need up to a second longer to show a share large in which nothing moves.
   */
  #smallShare: MediaStreamTrack | undefined
  /** Changes when the user is not wanted to share any more, whatever they answer. */
  #shareRequest = 0
  /**
   * One for each slot. The browser can only take a voice out of what the microphone picks
   * up if a plain element plays it (VOC-11).
   */
  #speakers: HTMLAudioElement[] = []
  /** How loud the voice in each slot is. */
  #levels: VoiceLevel[] = []
  #microphoneLevel: MicrophoneLevel | undefined
  #speaking = new Speaking()
  #speakingAt = 0
  #timer: ReturnType<typeof setTimeout> | undefined
  #microphone: MediaStreamTrack | undefined
  /** The keys for push to talk that the user holds. */
  #held = new Set<Key>()
  /** Mutes the microphone a moment after that. */
  #lastWord: ReturnType<typeof setTimeout> | undefined
  /** Lets go of the microphone. */
  #releaseMicrophone: (() => void) | undefined
  /** Lets go of the camera. */
  #releaseCamera: (() => void) | undefined

  constructor(surroundings: Surroundings) {
    this.#surroundings = surroundings
  }

  /** Starts at the beginning of a visit, or over again during one. */
  open(settings: VoiceSettings) {
    this.#reset()
    this.#settings = settings
    this.#connect()
  }

  /** Ends everything at the end of a visit, and lets go of the devices and the screen. */
  close() {
    this.#reset()
    this.#releaseMicrophone?.()
    this.#setMicrophone(undefined)
  }

  /** Leaves the microphone open but muted, because of what {@link prepare} says. */
  #reset() {
    this.#settings = undefined
    this.#disconnect()
    this.mute()
    this.turnOffCamera()
    this.connections = []
    this.stopShare()
    this.largeShare = undefined
    this.isInterrupted = this.isBlocked = false
    this.mutedUntil = undefined
    this.notice = this.cameraNotice = this.shareNotice = ''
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
    this.#replaceLarge()
  }

  /** Everyone whose share the user is on, and the user themselves if they share something. */
  get sharers(): string[] {
    const others = this.connections.filter((other) => other.has_share)
    const own = this.share ? [this.#surroundings.username()] : []
    return [...others.map(({ username }) => username), ...own]
  }

  /**
   * Whether the user sees their own share in the app (CUR-9). They do not if the marks are on the
   * real screen.
   */
  get hasPreview(): boolean {
    return !!this.share && !this.#surroundings.overlay.isOpen
  }

  /**
   * Shows another share large if the last one is over. Whoever begins to share later does not
   * take the place of what the user looks at.
   */
  #replaceLarge() {
    const { hasPreview, largeShare } = this
    const username = this.#surroundings.username()
    const visible = this.sharers.filter((sharer) => hasPreview || sharer !== username)
    if (!largeShare || !visible.includes(largeShare)) this.enlarge(visible[0])
  }

  /** Shows the share of someone large, and the last one as a thumbnail. */
  enlarge(username: string | undefined) {
    if (username === this.largeShare) return
    this.largeShare = username
    if (username) this.#surroundings.enlarge(username)
  }

  /** An admin has muted the user for everyone. With `null`, that is over. */
  setMutedUntil(until: string | null) {
    const wasMuted = !!this.mutedUntil
    this.mutedUntil = until ?? undefined
    if (until) {
      this.mute()
      this.notice = ''
    } else if (wasMuted) {
      this.notice = 'You are not muted by an admin any more.'
    }
  }

  /** Mutes or unmutes the microphone. The browser asks the user the first time. */
  toggleMicrophone() {
    if (this.isMuted) this.#openMicrophone()
    else this.mute()
  }

  /** Always leaves the microphone muted (PTT-8). */
  setPushToTalk(isOn: boolean) {
    this.mute()
    this.isPushToTalk = isOn
  }

  /**
   * Opens the microphone, but leaves it muted until the user holds a key. On a Mac, it does
   * not open while the window does not show, so it would be too late to wait for the key that
   * works in other apps.
   */
  prepare() {
    if (this.isPushToTalk && !this.#microphone) this.#openMicrophone()
  }

  /** The user has pressed a key for push to talk. The browser asks them the first time. */
  hold(key: Key) {
    if (!this.isPushToTalk) return
    clearTimeout(this.#lastWord)
    this.#held.add(key)
    if (this.isMuted) this.#openMicrophone()
  }

  /**
   * The user has released the key, or it does not count any more. If the browser is asking
   * for the microphone, it goes on: most users have to let go of the key to answer.
   */
  release(key: Key, isAtOnce = false) {
    if (!this.isPushToTalk) return
    const wasHeld = this.#held.delete(key)
    // The other key keeps the microphone open.
    if (this.#held.size) return
    if (isAtOnce) {
      clearTimeout(this.#lastWord)
      this.#stopSending()
    } else if (wasHeld) {
      this.#lastWord = setTimeout(() => this.#stopSending(), LAST_WORD_MS)
    }
  }

  #openMicrophone() {
    if (this.isAsking || this.mutedUntil) return
    this.notice = ''
    if (this.#microphone) return this.#unmute()
    this.isAsking = true
    this.#releaseMicrophone = devices.microphone.use((opened) => this.#receiveMicrophone(opened))
  }

  /** Also takes over from another microphone, and nobody has to connect again (SET-1). */
  #receiveMicrophone({ track, problem }: Opened) {
    const { isAsking } = this
    const isWanted = isAsking && (!this.isPushToTalk || !!this.#held.size)
    this.isAsking = false
    this.#setMicrophone(track)
    if (!track) {
      this.mute(problem)
      if (isAsking) this.notice = problem
    } else if (isWanted || !this.isMuted) {
      this.#unmute()
    } else {
      track.enabled = false
    }
  }

  #setMicrophone(track: MediaStreamTrack | undefined) {
    this.#microphone = track
    this.#microphoneLevel?.close()
    this.#microphoneLevel = track && new MicrophoneLevel(track)
  }

  #unmute() {
    this.#microphone!.enabled = true
    this.isMuted = false
    this.#send(this.#microphoneSender, this.#microphone!)
  }

  /** Also ends what holding a key has begun, so the user has to press it again. */
  mute(notice = '') {
    // The visit has ended before the user has answered, or they are away.
    if (this.isAsking) this.#releaseMicrophone?.()
    this.isAsking = false
    this.#held.clear()
    clearTimeout(this.#lastWord)
    this.#stopSending(notice)
  }

  /** From here on, nothing from the microphone leaves this computer. */
  #stopSending(notice = '') {
    if (this.isMuted) return
    this.isMuted = true
    this.notice = notice
    if (this.#microphone) this.#microphone.enabled = false
    this.#send(this.#microphoneSender, null)
  }

  /** Turns the camera on or off. The browser asks the user the first time. */
  toggleCamera() {
    if (this.camera) return this.turnOffCamera()
    if (this.isAskingForCamera) return
    this.cameraNotice = ''
    this.isAskingForCamera = true
    this.#releaseCamera = devices.camera.use((opened) => this.#receiveCamera(opened))
  }

  /** Also takes over from another camera, and nobody has to connect again (SET-1). */
  #receiveCamera({ track, problem }: Opened) {
    if (!track) {
      this.turnOffCamera()
      this.cameraNotice = problem
      return
    }
    const isOn = !!this.camera
    this.isAskingForCamera = false
    this.camera = new MediaStream([track])
    this.#send(this.#cameraSender, track)
    if (!isOn) this.#surroundings.setCamera(true)
  }

  /** Lets go of the camera, so that its light goes out too. */
  turnOffCamera(notice = '') {
    this.#releaseCamera?.()
    this.isAskingForCamera = false
    if (!this.camera) return
    this.camera = undefined
    this.cameraNotice = notice
    this.#send(this.#cameraSender, null)
    this.#surroundings.setCamera(false)
  }

  /**
   * Lets the user choose a screen or a window, and shows it to everyone they are connected to.
   * Browsers only allow this right after a click, and ask each time.
   */
  async startShare() {
    if (this.share || this.isAskingForShare) return
    this.shareNotice = ''
    this.isAskingForShare = true
    const request = ++this.#shareRequest
    let screen: Screen | undefined
    let notice = ''
    try {
      screen = await chooseScreen(SHARE_WISHES)
    } catch (error) {
      notice = explainShare(error as DOMException)
    }
    // The visit has ended before the user has answered.
    if (request !== this.#shareRequest) return screen?.stop()
    // First, so that it does not miss any marks. If it cannot open, there is a preview.
    if (screen) await this.#surroundings.overlay.open(screen.name)
    if (request !== this.#shareRequest) return screen?.stop()
    this.isAskingForShare = false
    this.shareNotice = notice
    if (!screen) return
    const { track } = screen
    if (track.readyState === 'ended') return this.stopShare()
    // Without this, browsers would blur the text to keep up with what moves (SHR-5).
    track.contentHint = 'text'
    // Browsers have a button of their own that ends it, and windows can be closed.
    track.addEventListener('ended', () => {
      if (screen === this.share) this.stopShare()
    })
    this.share = screen
    this.#smallShare = track.clone()
    this.#sendShare()
    this.#surroundings.setShare(true)
    // This is where they see what others point at, and where they can draw (CUR-4, CUR-9).
    if (this.hasPreview) this.enlarge(this.#surroundings.username())
  }

  stopShare() {
    this.#shareRequest++
    this.isAskingForShare = false
    this.#surroundings.overlay.close()
    if (!this.share) return
    this.share.stop()
    this.#smallShare?.stop()
    this.share = this.#smallShare = undefined
    this.#sendShare()
    this.#surroundings.setShare(false)
    this.#replaceLarge()
  }

  #sendShare() {
    const [sharp, small] = this.#shareSenders
    if (this.share && sharp && small) {
      keepSharp(sharp)
      keepSharp(small)
    }
    this.#send(sharp, this.share?.track ?? null)
    this.#send(small, this.#smallShare ?? null)
  }

  /** Everyone who the user hears speaking now, and the user, by username (VOC-7). */
  get speaking(): ReadonlySet<string> {
    return this.#speaking.usernames
  }

  /** Finds out who is speaking. Call this for every picture of the map. */
  updateSpeaking(now: number) {
    if (now - this.#speakingAt < SPEAKING_MS) return
    this.#speakingAt = now
    const levels = this.connections.map(({ username, slot }): [string, number] => [
      username,
      this.#levels[slot]?.read() ?? 0,
    ])
    if (!this.isMuted && this.#microphoneLevel) {
      levels.push([this.#surroundings.username(), this.#microphoneLevel.read()])
    }
    this.#speaking.update(levels, now)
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
    const { level: personal, isMuted } = this.volumeOf(username)
    const level = personal * (appVolumes.current.voice / 100)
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
    this.#microphoneSender = link.addTransceiver('audio', { direction: 'sendonly' }).sender
    const { slots } = this.#settings
    this.#levels = []
    this.#speakers = Array.from({ length: slots }, () => {
      const { receiver } = link.addTransceiver('audio', { direction: 'recvonly' })
      this.#levels.push(new VoiceLevel(receiver))
      const speaker = new Audio()
      speaker.volume = 0
      speaker.srcObject = new MediaStream([receiver.track])
      // Some browsers let a silent element play, and only stop it when it gets louder.
      speaker.addEventListener('pause', () => {
        if (this.#speakers.includes(speaker)) this.isBlocked = true
      })
      devices.speaker.add(speaker)
      return speaker
    })
    this.#cameraSender = addVideo(link, {
      direction: 'sendonly',
      sendEncodings: [CAMERA_LIMITS],
    }).sender
    const addPictures = () =>
      Array.from({ length: slots }, () => {
        return new MediaStream([addVideo(link, { direction: 'recvonly' }).receiver.track])
      })
    this.pictures = addPictures()
    this.#shareSenders = [SHARE_LIMITS, SMALL_SHARE_LIMITS].map((limits) => {
      return addVideo(link, { direction: 'sendonly', sendEncodings: [limits] }).sender
    })
    this.sharePictures = addPictures()
    this.updateVolumes()
    this.#play()
    if (!this.isMuted) this.#send(this.#microphoneSender, this.#microphone!)
    if (this.camera) this.#send(this.#cameraSender, this.camera.getVideoTracks()[0]!)
    if (this.share) this.#sendShare()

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
    this.#link = this.#microphoneSender = this.#cameraSender = undefined
    for (const speaker of this.#speakers) {
      speaker.srcObject = null
      devices.speaker.remove(speaker)
    }
    this.#speakers = []
    this.#levels = []
    this.#shareSenders = []
    this.pictures = this.sharePictures = []
  }

  /** Makes a new connection after a while, unless this one works again by then. */
  #retry(wait: number) {
    this.isInterrupted = true
    clearTimeout(this.#timer)
    this.#timer = setTimeout(() => this.#connect(), wait)
  }

  #send(sender: RTCRtpSender | undefined, track: MediaStreamTrack | null) {
    // It only fails if the connection is closed, and the next one starts with the track.
    sender?.replaceTrack(track).catch(() => {})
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
}

/**
 * Never makes pictures smaller than they should be, whatever the network does. Text would be hard
 * to read otherwise, so there are fewer pictures instead (SHR-5).
 */
function keepSharp(sender: RTCRtpSender) {
  const parameters = sender.getParameters()
  parameters.degradationPreference = 'maintain-resolution'
  // It only fails if the connection is closed, and the next one starts with this.
  sender.setParameters(parameters).catch(() => {})
}

/** Adds a line for video to a connection. */
function addVideo(link: RTCPeerConnection, init: RTCRtpTransceiverInit): RTCRtpTransceiver {
  const transceiver = link.addTransceiver('video', init)
  // The service only knows this one. With all others, the offer would be three times as long.
  const { codecs } = RTCRtpReceiver.getCapabilities('video')!
  const wanted = ['video/VP8', 'video/rtx']
  transceiver.setCodecPreferences(codecs.filter(({ mimeType }) => wanted.includes(mimeType)))
  return transceiver
}
