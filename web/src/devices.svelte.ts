import { explain, type InputName } from './permissions'
import { recall, remember } from './storage'

type DeviceName = InputName | 'speaker'

/** A device that the user has chosen. The label is for when it is not connected. */
interface Choice {
  id: string
  label: string
}

/** What became of opening a device. The problem is ready to show. */
export type Opened =
  | { track: MediaStreamTrack; problem?: undefined }
  | { track?: undefined; problem: string }

/** A part of the app that uses a device. */
interface User {
  receive: (opened: Opened) => void
  track?: MediaStreamTrack
}

/** What the lounge wants from each device, which the browser follows if it can. */
const wishes: Record<InputName, MediaTrackConstraints> = {
  // Takes out echo and steady background noise (VOC-11)
  microphone: { echoCancellation: true, noiseSuppression: true, autoGainControl: true },
  // As large as a tile on a sharp screen. Every tile that a user sees comes at this size.
  camera: { width: 320, height: 180, frameRate: { ideal: 15, max: 30 } },
}

const kinds: Record<DeviceName, MediaDeviceKind> = {
  microphone: 'audioinput',
  speaker: 'audiooutput',
  camera: 'videoinput',
}

/** Chrome lists the system's own choices a second time under these. */
const ALIASES = ['default', 'communications']

/** One kind of device, and which one the user has chosen (SET-1). */
abstract class Device<Name extends DeviceName> {
  readonly name: Name
  /** Not set while the system decides. */
  choice = $state.raw<Choice>()
  /** Everything that is connected. Empty until the browser tells, which can be never. */
  connected = $state.raw<Choice[]>([])

  constructor(name: Name) {
    this.name = name
    this.choice = recall(name) as Choice | undefined
  }

  /** Whether the chosen device is known to be missing. The system's choice stands in. */
  get isMissing(): boolean {
    return !!this.choice && !!this.connected.length && !this.#find(this.choice.id)
  }

  /** Changes to another device at once, or to the system's choice if the id is empty. */
  choose(id: string) {
    if (id === (this.choice?.id ?? '')) return
    this.choice = this.#find(id)
    remember(this.name, this.choice)
    this.apply()
  }

  /** Takes in what is connected now. */
  update(all: MediaDeviceInfo[]) {
    // Without a label, it is only a sign that there is something.
    this.connected = all
      .filter(({ kind, label }) => kind === kinds[this.name] && label)
      .map(({ deviceId, label }) => ({ id: deviceId, label }))
      .filter(({ id }) => id && !ALIASES.includes(id))
    if (!this.isMissing) return
    // Browsers can give out new ids, for example after the user has deleted cookies.
    const same = this.connected.filter(({ label }) => label === this.choice!.label)
    if (same.length === 1) this.choose(same[0]!.id)
  }

  /** Makes everything that uses the device follow the choice. */
  abstract apply(): void

  #find(id: string): Choice | undefined {
    return this.connected.find((device) => device.id === id)
  }
}

/**
 * The microphone or the camera.
 *
 * Browsers do not open two microphones at once: Firefox refuses the second one, and Safari
 * drops the first. So the lounge opens each kind of device once, and every part of the app
 * that uses it gets a track of its own.
 */
class Input extends Device<InputName> {
  #users = new Set<User>()
  /** Set from the moment that the device is being opened until it is closed. */
  #opening: Promise<Opened> | undefined
  /** The device while it is open. */
  #source: MediaStreamTrack | undefined
  /** What the user had chosen when it was opened, unless that was missing. */
  #opened: Choice | undefined

  /**
   * Turns on the device, and lets go of it when the returned function is called. The
   * browser may ask the user first.
   *
   * `receive` gets the track, and another one each time the user changes to another device.
   * The last one has ended by then. If there is a problem, it is over, and there is nothing
   * to let go of.
   */
  use(receive: (opened: Opened) => void): () => void {
    const user: User = { receive }
    this.#users.add(user)
    this.#handOut([user])
    return () => {
      this.#users.delete(user)
      user.track?.stop()
      if (!this.#users.size) this.#close()
    }
  }

  override apply() {
    // While it is still being opened, that takes care of the change.
    if (!this.#source) return
    const users = [...this.#users]
    // All of them have to end first, or Firefox would not open another one.
    for (const user of users) user.track?.stop()
    this.#close()
    this.#handOut(users)
  }

  /** Goes back to the chosen device if it was missing and is there again. */
  restore() {
    if (this.choice && !this.isMissing && this.#opened !== this.choice) this.apply()
  }

  async #handOut(users: User[]) {
    this.#opening ??= this.#open()
    const opened = await this.#opening
    for (const user of users) {
      // Some may have let go of it in the meantime.
      if (!this.#users.has(user)) continue
      if (opened.track) {
        user.track = opened.track.clone()
        user.receive({ track: user.track })
      } else {
        this.#users.delete(user)
        user.receive(opened)
      }
    }
  }

  async #open(): Promise<Opened> {
    while (true) {
      const { choice } = this
      const { isChosen, ...opened } = await open(this.name, choice)
      const { track } = opened
      if (this.#users.size && choice !== this.choice) {
        track?.stop()
        continue
      }
      if (!track || !this.#users.size) {
        track?.stop()
        this.#opening = undefined
        return opened
      }
      this.#source = track
      this.#opened = isChosen ? choice : undefined
      track.addEventListener('ended', () => {
        if (track === this.#source) this.#lose()
      })
      // The browser tells more now that the user has allowed something.
      refresh()
      return opened
    }
  }

  #close() {
    // The question of the browser may still be open. Whoever comes next waits for the same.
    if (!this.#source) return
    this.#source.stop()
    this.#source = this.#opened = this.#opening = undefined
  }

  /** The device was unplugged, or the user does not allow it any more. */
  #lose() {
    this.#close()
    const users = [...this.#users]
    this.#users.clear()
    for (const { track, receive } of users) {
      track?.stop()
      receive({ problem: `Your ${this.name} was disconnected.` })
    }
  }
}

/** Where all sound comes out. */
class Speaker extends Device<'speaker'> {
  #players = new Set<HTMLAudioElement>()

  /** Makes a player use the speaker, also after each change. */
  add(player: HTMLAudioElement): Promise<void> {
    this.#players.add(player)
    return this.#route(player)
  }

  remove(player: HTMLAudioElement) {
    this.#players.delete(player)
  }

  override update(all: MediaDeviceInfo[]) {
    super.update(all)
    this.apply()
  }

  override apply() {
    for (const player of this.#players) this.#route(player)
  }

  async #route(player: HTMLAudioElement) {
    const id = this.#id
    if (player.sinkId === id) return
    try {
      await player.setSinkId(id)
    } catch {
      // Some browsers do not allow it before the microphone. The next update tries again.
      if (id === this.#id) await player.setSinkId('').catch(() => {})
    }
  }

  /** As browsers want it, where the system's choice is empty. */
  get #id(): string {
    return (!this.isMissing && this.choice?.id) || ''
  }
}

/** The microphone, the speaker and the camera of this computer. */
export const devices = {
  microphone: new Input('microphone'),
  speaker: new Speaker('speaker'),
  camera: new Input('camera'),
}

/** Finds out what is connected. Browsers only tell what the user has allowed. */
export async function refresh() {
  const all = await navigator.mediaDevices.enumerateDevices().catch(() => [])
  for (const device of Object.values(devices)) device.update(all)
}

// There are none on a page that is not secure, which the app does not use.
navigator.mediaDevices?.addEventListener('devicechange', async () => {
  await refresh()
  devices.microphone.restore()
  devices.camera.restore()
})

/** Opens a device, or the system's choice if the chosen one is missing. */
async function open(
  name: InputName,
  choice?: Choice,
): Promise<Opened & { isChosen?: boolean }> {
  const wish = { ...wishes[name], ...(choice && { deviceId: { exact: choice.id } }) }
  try {
    const stream = await navigator.mediaDevices.getUserMedia(
      name === 'microphone' ? { audio: wish } : { video: wish },
    )
    return { track: stream.getTracks()[0]!, isChosen: !!choice }
  } catch (error) {
    const problem = error as DOMException
    if (choice && ['OverconstrainedError', 'NotFoundError'].includes(problem.name)) {
      return open(name)
    }
    return { problem: await explain(name, problem) }
  }
}
