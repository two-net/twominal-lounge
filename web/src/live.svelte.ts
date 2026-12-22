import { SvelteMap } from 'svelte/reactivity'
import type { Appearance } from './appearance'
import type { Emote } from './emotes'
import { areaName } from './map'
import type { PersonStatus } from './status'
import { Me, Other, type Spot, type WalkEnd } from './walking'

/** The settings that the service sends to its apps. See `src/live.rs`. */
export interface AppSettings {
  voice: { full_volume_tiles: number; range_tiles: number }
  share: { fade_seconds: number }
}

/** Someone in the lounge. The username is unique, and it never changes. */
export interface Person extends Appearance {
  username: string
  level: number
  status: PersonStatus
}

type ServiceMessage =
  | { type: 'in_line'; place: number }
  | { type: 'welcome'; username: string; settings: AppSettings; people: (Person & Spot)[] }
  | ({ type: 'person' } & Person & Spot)
  | ({ type: 'moved'; username: string } & Spot)
  | { type: 'emoted'; username: string; emote: Emote }
  | ({ type: 'put_back' } & Spot)
  | { type: 'left'; username: string }
  | { type: 'first_visit' }
  | { type: 'signed_out' }
  | { type: 'entered_elsewhere' }

type Status =
  | 'connecting'
  | 'connected'
  | 'disconnected'
  | 'insecure'
  | 'signed_out'
  /** The lounge is full, and the service lets the user in when it is their turn (MAP-10). */
  | 'in_line'
  /** The user does not want to wait any more. */
  | 'left_line'
  /** The user has not been in the lounge yet, and chooses an avatar first (ACC-5). */
  | 'first_visit'
  /**
   * The account is in the lounge, or in line for it, on another device. Only the user
   * may connect again, or two devices would keep taking the visit from each other
   * (ACC-7).
   */
  | 'entered_elsewhere'

/** The live connection to the service. */
class Live {
  status = $state<Status>('connecting')
  /** Set from the first time the app is connected. */
  username = $state('')
  /** Set from the first time the app is connected. */
  settings = $state.raw<AppSettings>()
  /** The place of the user in line, where 1 is next. Not set once they are in the lounge. */
  placeInLine = $state<number>()
  /** Everyone in the lounge while the app is connected. */
  people = $state.raw<Person[]>([])
  /** The user of this app, as everyone sees them. */
  me = $derived(this.people.find((person) => person.username === this.username))
  /**
   * The name of the area that everyone is in, by username. Unlike the exact place, this
   * changes rarely, so Svelte can watch it.
   */
  areas = new SvelteMap<string, string>()
  /** Where the user of this app is. */
  walker: Me | undefined
  /** Where everyone else is, by username. */
  others = new Map<string, Other>()
  /** How many times the service has put this user back. */
  #putBacks = 0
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
    this.placeInLine = undefined
    // The next visit starts at the entrance.
    this.walker = undefined
    this.others.clear()
    this.areas.clear()
    this.#putBacks = 0
    // The address has no scheme on purpose: from an https page, the browser
    // then always makes an encrypted connection.
    const socket = new WebSocket('/live')
    this.#socket = socket
    socket.addEventListener('message', (event: MessageEvent<string>) => {
      // The last ones can still arrive after the user has left the line.
      if (this.#socket === socket) this.#receive(JSON.parse(event.data) as ServiceMessage)
    })
    // This also follows every failed attempt to connect.
    socket.addEventListener('close', () => {
      if (this.#socket === socket) this.status = 'disconnected'
    })
  }

  /** Gives up the place in line, which moves up everyone behind it. */
  leaveLine() {
    const socket = this.#socket
    this.#socket = undefined
    this.status = 'left_line'
    socket?.close()
  }

  #receive(message: ServiceMessage) {
    switch (message.type) {
      case 'in_line':
        this.placeInLine = message.place
        this.status = 'in_line'
        break
      case 'welcome':
        this.placeInLine = undefined
        this.username = message.username
        this.settings = message.settings
        this.people = message.people
        for (const username of this.others.keys()) {
          if (!message.people.some((person) => person.username === username)) {
            this.others.delete(username)
            this.areas.delete(username)
          }
        }
        for (const person of message.people) this.#place(person.username, person)
        this.status = 'connected'
        break
      case 'person':
        this.people = [...this.#without(message.username), message]
        this.#place(message.username, message)
        break
      case 'moved':
        this.#place(message.username, message)
        break
      case 'emoted':
        // The avatar of the user plays it already.
        this.others.get(message.username)?.react(message.emote)
        break
      case 'put_back':
        this.#putBacks++
        this.walker?.putBack(message)
        break
      case 'left':
        this.people = this.#without(message.username)
        this.others.delete(message.username)
        this.areas.delete(message.username)
        break
      case 'signed_out':
      case 'first_visit':
      case 'entered_elsewhere':
        // The service hangs up now, which is not a problem to report.
        this.#socket = undefined
        this.status = message.type
        break
    }
  }

  /** Walks to someone, and tells how that ends (MAP-6). */
  walkToPerson(username: string, onend: (how: WalkEnd) => void) {
    this.walker?.walkToPerson(() => this.others.get(username)?.tile, onend)
  }

  #without(username: string) {
    return this.people.filter((person) => person.username !== username)
  }

  #place(username: string, spot: Spot) {
    this.areas.set(username, areaName(spot))
    if (username === this.username) {
      // After that, this app knows first. The service only speaks up if it does not
      // agree.
      this.walker ??= new Me(spot, {
        move: ({ x, y, facing }) => {
          this.#send({ type: 'move', x, y, facing, put_backs: this.#putBacks })
        },
        emote: (emote) => this.#send({ type: 'emote', emote }),
        isTaken: (seat) => {
          return [...this.others.values()].some(({ tile }) => tile.x === seat.x && tile.y === seat.y)
        },
      })
      return
    }
    const other = this.others.get(username)
    if (other) other.receive(spot)
    else this.others.set(username, new Other(spot))
  }

  #send(message: { type: 'move' | 'emote'; [key: string]: unknown }) {
    // While the connection is closing, there is nobody to tell.
    if (this.#socket?.readyState === WebSocket.OPEN) this.#socket.send(JSON.stringify(message))
  }
}

export const live = new Live()
