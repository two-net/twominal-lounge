import { SvelteMap } from 'svelte/reactivity'
import { Activity } from './activity'
import type { Appearance, NamedPet, PetKind } from './appearance'
import { Chat, type Deletion, type Delivery } from './chat.svelte'
import { effects } from './effects'
import type { Emote } from './emotes'
import type { Condition, Hit } from './fighting'
import { appKeys, type Keys } from './keys.svelte'
import {
  areaName,
  doorwayAt,
  dummies,
  isLoungeFloor,
  isTrainingRoom,
  meetingRoom,
  type Tile,
} from './map'
import { Marks, type Action, type Marked } from './marks.svelte'
import { appMotion, type ReducedMotion } from './motion.svelte'
import type { Spot } from './mover'
import { ShareOverlay } from './overlay.svelte'
import { post } from './post'
import type { PersonStatus } from './status'
import { recall, remember } from './storage'
import { appTheme, type Theme } from './theme.svelte'
import { Dummy, type DummyState, type Progress } from './training'
import { Voice, type Connection, type VoiceSettings } from './voice.svelte'
import { appVolumes, type Volumes } from './volumes.svelte'
import { Me, Other, type WalkEnd } from './walking'

/** The settings that the service sends to its apps. See `src/live.rs`. */
export interface AppSettings {
  voice: VoiceSettings
  share: { fade_seconds: number }
  combat: { cooldown_ms: number }
}

/** Someone in the lounge. The username is unique, and it never changes. */
export interface Person extends Appearance {
  username: string
  level: number
  status: PersonStatus
}

/** The door of a meeting room (MAP-9). */
export interface Door {
  /** The name of the room. */
  room: string
  is_locked: boolean
  /** Those who wait in the doorway of a locked room. */
  knocks: { username: string; is_let_in: boolean }[]
}

type ServiceMessage =
  | { type: 'in_line'; place: number }
  | {
      type: 'welcome'
      username: string
      is_admin: boolean
      settings: AppSettings
      push_to_talk: boolean
      keys: Keys
      theme: Theme
      reduced_motion: ReducedMotion
      volumes: Volumes
      progress: Progress
      pets: NamedPet[]
      blocked: string[]
      muted_until: string | null
      people: (Person & Condition & Spot)[]
      doors: Door[]
      dummies: DummyState[]
    }
  | ({ type: 'person' } & Person & Condition & Spot)
  | ({ type: 'moved'; username: string } & Spot)
  | { type: 'emoted'; username: string; emote: Emote }
  | { type: 'pet_happy'; username: string }
  | { type: 'attacked'; username: string; hit: Hit | DummyState | null }
  | ({ type: 'leveled_up'; username: string; level: number } & Condition)
  | ({ type: 'progress' } & Progress)
  | ({ type: 'put_back' } & Spot)
  | { type: 'left'; username: string }
  | ({ type: 'door' } & Door)
  | { type: 'voice_answer'; answer: string }
  | { type: 'connected'; people: Connection[] }
  | ({ type: 'message' } & Delivery)
  | ({ type: 'deleted' } & Deletion)
  | ({ type: 'marks' } & Marked)
  | { type: 'muted'; until: string | null }
  | { type: 'first_visit' }
  | { type: 'signed_out' }
  | { type: 'entered_elsewhere' }
  | { type: 'removed' }
  | { type: 'banned'; until: string | null }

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
  /** The user can test the microphone, the speaker and the camera first (VOC-9). */
  | 'device_check'
  /**
   * The account is in the lounge, or in line for it, on another device. Only the user
   * may connect again, or two devices would keep taking the visit from each other
   * (ACC-7).
   */
  | 'entered_elsewhere'
  /** An admin has removed the user, who can enter again (MOD-4). */
  | 'removed'
  /** An admin has banned the user, who cannot enter now (MOD-4). */
  | 'banned'

/** How near a pet has to be to play with it with a key, in tiles. This has all tiles around. */
const PLAY_REACH = 1.5

/** Whether the test of the devices is `'due'` or `'done'` on this device. */
const DEVICE_CHECK = 'device_check'

/** The live connection to the service. */
class Live {
  status = $state<Status>('connecting')
  /** Set from the first time the app is connected, until the user signs out. */
  username = $state('')
  /** Whether to show what only admins can do. The service checks it again each time (MOD-3). */
  isAdmin = $state(false)
  /** When a ban ends, or `null` if it is for good. It only means something while there is one. */
  bannedUntil = $state<string | null>(null)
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
  /** The doors that are locked, by the name of their room. All others are open. */
  doors = new SvelteMap<string, Door>()
  /** The name of the meeting room that the user of this app is in. */
  room = $state<string>()
  /** The name of the meeting room whose doorway the user of this app is in. */
  doorway = $state<string>()
  /** The knock of the user, for as long as they are in the doorway. */
  #knock = $derived(
    this.doors.get(this.doorway ?? '')?.knocks.find(({ username }) => username === this.username),
  )
  /** Whether knocking is what the user has to do to get in. */
  canKnock = $derived(
    this.doors.has(this.doorway ?? '') && !this.isFull(this.doorway!) && !this.#knock,
  )
  /** Whether someone has let in the user, who is still in the doorway. */
  isLetIn = $derived(this.#knock?.is_let_in ?? false)
  /** The level and the EXP of the user. Set from the first time that they are in the lounge. */
  progress = $state.raw<Progress>()
  /** The names of the user's own pets, also of those at home. */
  petNames = $state.raw<Partial<Record<PetKind, string | null>>>({})
  /** Everyone who the user has blocked, also those who are not here. They do not know (MOD-1). */
  blocked = $state.raw<ReadonlySet<string>>(new Set())
  /** The last level that the user has reached during this visit. */
  newLevel = $state<number>()
  /** Where the user of this app is. */
  walker: Me | undefined
  /** Where everyone else is, by username. */
  others = new Map<string, Other>()
  /** The targets in the training room. */
  dummies = dummies.map((tile) => new Dummy(tile))
  /** The marks on the real screen while the user shares it, only on desktop. */
  overlay = new ShareOverlay({
    send: (action) => this.#mark(this.username, action),
    username: () => this.username,
    fadeSeconds: () => this.#fadeSeconds,
  })
  /** The voices, videos and shares of those who are near, and what this user sends to them. */
  voice = new Voice({
    offer: (offer) => this.#send({ type: 'open_voice', offer }),
    setCamera: (isOn) => this.#send({ type: 'camera', is_on: isOn }),
    setShare: (isOn) => {
      // The pointer is part of every picture. In the app, the user points at the preview.
      this.#send({ type: 'share', is_on: isOn, has_pointer: this.overlay.isOpen })
      this.#keepMarks()
    },
    overlay: this.overlay,
    enlarge: (username) => this.#send({ type: 'enlarge', username }),
    username: () => this.username,
    me: () => this.walker,
    other: (username) => this.others.get(username),
  })
  /** Where people point on shares, and what they draw there. */
  marks = new Marks({
    send: (sharer, action) => this.#mark(sharer, action),
    username: () => this.username,
    fadeSeconds: () => this.#fadeSeconds,
  })
  /** What people write to each other. */
  chat = new Chat({
    username: () => this.username,
    isQuiet: () => this.me?.status === 'do_not_disturb',
  })
  /** Whether the user will be able to test the devices before entering. */
  needsDeviceCheck = $state(recall(DEVICE_CHECK) !== 'done')
  /** How many times the service has put this user back. */
  #putBacks = 0
  #activity = new Activity(() => this.#send({ type: 'active' }))
  /** The connection in use. Older ones have nothing to say any more. */
  #socket: WebSocket | undefined

  /** Goes to where the user was when the page opens. */
  start() {
    // Some browsers need a reload before they allow a device, so that must not skip this.
    if (recall(DEVICE_CHECK) === 'due') this.status = 'device_check'
    else this.connect()
  }

  /**
   * Enters after the user has signed in, or has gone through the steps before the first
   * visit. The first time on each device, they can test it before that.
   */
  arrive() {
    if (!this.needsDeviceCheck) return this.connect()
    remember(DEVICE_CHECK, 'due')
    this.status = 'device_check'
  }

  finishDeviceCheck() {
    remember(DEVICE_CHECK, 'done')
    this.needsDeviceCheck = false
    this.connect()
  }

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
    this.doors.clear()
    this.room = this.doorway = undefined
    this.newLevel = undefined
    this.#putBacks = 0
    this.#activity.startOver()
    this.#leaveOthers()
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
      if (this.#socket !== socket) return
      this.status = 'disconnected'
      this.#leaveOthers()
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
        this.isAdmin = message.is_admin
        this.settings = message.settings
        this.progress = message.progress
        this.people = message.people
        for (const username of this.others.keys()) {
          if (!message.people.some((person) => person.username === username)) {
            this.others.delete(username)
            this.areas.delete(username)
          }
        }
        // If this comes again during a visit, the service does not know the latest.
        if (this.status !== 'connected') {
          this.voice.setPushToTalk(message.push_to_talk)
          appKeys.use(message.keys)
          appTheme.use(message.theme)
          appMotion.use(message.reduced_motion)
          appVolumes.use(message.volumes)
          this.petNames = Object.fromEntries(message.pets.map(({ kind, name }) => [kind, name]))
          this.blocked = new Set(message.blocked)
        }
        for (const person of message.people) this.#show(person)
        this.doors.clear()
        for (const door of message.doors) this.doors.set(door.room, door)
        for (const dummy of this.dummies) dummy.receive({ health: 1, returns_in_ms: 0 })
        for (const state of message.dummies) this.dummyAt(state)?.receive(state)
        this.status = 'connected'
        this.marks.forget()
        this.voice.open(message.settings.voice)
        this.voice.setMutedUntil(message.muted_until)
        this.chat.start()
        break
      case 'person':
        this.people = [...this.#without(message.username), message]
        this.#show(message)
        // Nobody should be heard or seen who may have left their desk (STA-1).
        if (message.username === this.username && message.status === 'away') {
          this.voice.mute('Your microphone was muted because you were away.')
          this.voice.turnOffCamera('Your camera was turned off because you were away.')
        }
        break
      case 'moved':
        this.#place(message.username, message)
        break
      case 'emoted':
        // The avatar of the user plays it already.
        this.others.get(message.username)?.react(message.emote)
        break
      case 'pet_happy':
        this.#walkerOf(message.username)?.pet?.play()
        break
      case 'attacked':
        // The avatar of the user shows it already.
        this.others.get(message.username)?.attack()
        this.#walkerOf(message.username)?.fighter.expose()
        if (message.hit) this.#showHit(message.hit, message.username)
        break
      case 'leveled_up':
        this.people = this.people.map((person) =>
          person.username === message.username ? { ...person, level: message.level } : person,
        )
        this.#walkerOf(message.username)?.levelUp(message.level, message)
        if (message.username === this.username) {
          this.newLevel = message.level
          effects.play('level_up')
        }
        break
      case 'progress':
        this.walker?.gain(message.total_exp - (this.progress?.total_exp ?? 0))
        this.progress = message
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
      case 'door':
        this.#changeDoor(message)
        break
      case 'voice_answer':
        this.voice.accept(message.answer)
        break
      case 'connected':
        this.voice.setConnections(message.people)
        this.#keepMarks()
        break
      case 'marks':
        this.marks.receive(message)
        if (message.sharer === this.username) this.overlay.receive(message)
        break
      case 'message':
        this.chat.receive(message)
        break
      case 'deleted':
        this.chat.remove(message)
        break
      case 'muted':
        this.voice.setMutedUntil(message.until)
        break
      case 'signed_out':
      case 'first_visit':
      case 'entered_elsewhere':
      case 'removed':
      case 'banned':
        // The service hangs up now, which is not a problem to report.
        this.#socket = undefined
        this.status = message.type
        this.#leaveOthers()
        if (message.type === 'banned') this.bannedUntil = message.until
        if (message.type === 'signed_out') {
          this.username = ''
          this.isAdmin = false
          this.chat.forget()
          // Unlike the theme, these belong to the account, and somebody else may sign in next.
          appMotion.use('system')
          appVolumes.reset()
          appKeys.reset()
        }
        break
    }
    // The map does this for every picture, but there are none while the page is hidden.
    if (document.hidden) this.voice.updateVolumes()
  }

  /** Walks to someone, and tells how that ends (MAP-6). */
  walkToPerson(username: string, onend: (how: WalkEnd) => void) {
    this.walker?.walkToPerson(() => this.others.get(username)?.tile, onend)
  }

  /** The dummy on a tile, if there is one. */
  dummyAt({ x, y }: Tile): Dummy | undefined {
    return this.dummies.find(({ tile }) => tile.x === x && tile.y === y)
  }

  /** Whether nobody else can enter a meeting room (VOC-4). */
  isFull(room: string): boolean {
    const inside = [...this.areas.values()].filter((area) => area === room)
    return !!this.settings && inside.length >= this.settings.voice.max_people
  }

  /** Whether someone cannot attack others or be attacked now (PVP-2). */
  isProtected({ status }: Person, { tile, fighter }: Me | Other): boolean {
    const isElsewhere = !isLoungeFloor(tile) || status === 'do_not_disturb' || status === 'away'
    return isElsewhere || fighter.isProtected
  }

  /** Locks or unlocks the meeting room that the user is in. */
  lock(isLocked: boolean) {
    this.#send({ type: 'lock', is_locked: isLocked })
  }

  /** Knocks on the locked door that the user is at. */
  knock() {
    this.#send({ type: 'knock' })
  }

  /** Lets in someone who has knocked on the door of the room that the user is in. */
  letIn(username: string) {
    this.#send({ type: 'let_in', username })
  }

  /** Plays with the pet of someone. The service then shows it to everyone, and to this app too. */
  playWithPet(username: string) {
    this.#send({ type: 'play_with_pet', username })
  }

  /**
   * Blocks someone, or undoes that. The service then ends or allows all contact between the two at
   * once. If it did not work, this returns what to tell the user.
   */
  async setBlock(username: string, isBlocked: boolean): Promise<string> {
    const user = this.username
    const { problem } = await post('/block', { username, is_blocked: isBlocked })
    // Someone else can have signed in since then.
    if (problem || this.username !== user) return problem
    const others = [...this.blocked].filter((other) => other !== username)
    this.blocked = new Set(isBlocked ? [...others, username] : others)
    this.chat.followBlock(username)
    return ''
  }

  /** Signs the device out. If that did not work, this returns what to tell the user. */
  async signOut(): Promise<string> {
    try {
      const response = await fetch('/sign-out', { method: 'POST' })
      if (response.ok) return ''
    } catch {
      // The service did not answer.
    }
    return 'You are still signed in, because the lounge did not answer. Try again.'
  }

  /** Keeps the user from being away. Call this whenever they do something (STA-1). */
  noteActivity() {
    this.#activity.note()
  }

  /** Ends everything that is between the user and those near them. */
  #leaveOthers() {
    this.voice.close()
    this.marks.forget()
  }

  /** Everything on a share is gone as soon as it ends, or the user does not see it any more. */
  #keepMarks() {
    this.marks.keepOnly(this.voice.sharers)
  }

  /** How long a finished line stays on a share. */
  get #fadeSeconds(): number {
    return this.settings?.share.fade_seconds ?? 0
  }

  #mark(sharer: string, action: Action) {
    this.#send({ type: 'mark', sharer, ...action })
  }

  #canEnter(room: string): boolean {
    const door = this.doors.get(room)
    const isLetIn = door?.knocks.some((knock) => knock.is_let_in && knock.username === this.username)
    return !this.isFull(room) && (!door || !!isLetIn)
  }

  #changeDoor(door: Door) {
    const before = this.doors.get(door.room)?.knocks ?? []
    const isNew = ({ username }: { username: string }) =>
      !before.some((knock) => knock.username === username)
    if (door.room === this.room && door.knocks.some(isNew)) effects.play('knock')
    const hasKnocked = this.#knock && this.doorway === door.room
    if (door.is_locked) this.doors.set(door.room, door)
    else this.doors.delete(door.room)
    // Whoever has knocked wants to go in. They may be on their way to somewhere else by
    // now, and the service does not know yet.
    const doorway = this.walker && doorwayAt(this.walker.tile)
    if (hasKnocked && doorway?.room === door.room && this.#canEnter(door.room)) {
      this.walker?.walkTo(doorway.inside)
    }
  }

  #walkerOf(username: string): Me | Other | undefined {
    return username === this.username ? this.walker : this.others.get(username)
  }

  #showHit(hit: Hit | DummyState, attacker: string) {
    const isByMe = attacker === this.username
    if ('username' in hit) {
      this.#walkerOf(hit.username)?.takeHit(hit)
      const isOnMe = hit.username === this.username
      if (!isByMe && !isOnMe) return
      effects.play(!hit.health ? 'knockout' : isOnMe ? 'hurt' : 'hit')
    } else {
      this.dummyAt(hit)?.takeHit(hit, this.#walkerOf(attacker)?.tile.x ?? hit.x)
      if (isByMe) effects.play(hit.health ? 'hit' : 'beaten')
    }
  }

  #without(username: string) {
    return this.people.filter((person) => person.username !== username)
  }

  /** Shows someone who has entered, or who appears in a new way. */
  #show(person: Person & Condition & Spot) {
    const { username, pet } = person
    this.#place(username, person)
    const walker = this.#walkerOf(username)
    walker?.fighter.receive(person)
    walker?.bring(pet)
    if (pet && username === this.username) {
      this.petNames = { ...this.petNames, [pet.kind]: pet.name }
    }
  }

  /** Plays with the pet that is nearest to the user, if one is near enough. */
  #playWithNearestPet() {
    const { x, y } = this.walker!
    let nearest: string | undefined
    let least = PLAY_REACH
    for (const { username } of this.people) {
      const pet = this.#walkerOf(username)?.pet
      if (!pet) continue
      const distance = Math.hypot(pet.x - x, pet.y - y)
      if (distance <= least) [nearest, least] = [username, distance]
    }
    if (nearest) this.playWithPet(nearest)
  }

  #place(username: string, spot: Spot) {
    this.areas.set(username, areaName(spot))
    if (username === this.username) {
      this.room = meetingRoom(spot)
      this.doorway = doorwayAt(spot)?.room
      // After that, this app knows first. The service only speaks up if it does not
      // agree.
      this.walker ??= new Me(spot, {
        move: ({ x, y, facing }) => {
          this.#send({ type: 'move', x, y, facing, put_backs: this.#putBacks })
        },
        emote: (emote) => this.#send({ type: 'emote', emote }),
        attack: () => this.#send({ type: 'attack' }),
        playWithPet: () => this.#playWithNearestPet(),
        canFight: () => {
          const { tile } = this.walker!
          // Whoever presses the key is not away any more, even if the service has not said so yet.
          const canHitOthers = isLoungeFloor(tile) && this.me?.status !== 'do_not_disturb'
          return canHitOthers || isTrainingRoom(tile)
        },
        attackGapMs: () => this.settings?.combat.cooldown_ms ?? Infinity,
        isTaken: (seat) => {
          return [...this.others.values()].some(({ tile }) => tile.x === seat.x && tile.y === seat.y)
        },
        canPass: (from, to) => {
          const room = meetingRoom(to)
          return !room || room === meetingRoom(from) || this.#canEnter(room)
        },
      })
      return
    }
    const other = this.others.get(username)
    if (other) other.receive(spot)
    else this.others.set(username, new Other(spot))
  }

  #send(message: {
    type:
      | 'move'
      | 'emote'
      | 'attack'
      | 'play_with_pet'
      | 'lock'
      | 'knock'
      | 'let_in'
      | 'active'
      | 'open_voice'
      | 'camera'
      | 'share'
      | 'enlarge'
      | 'mark'
    [key: string]: unknown
  }) {
    // While the connection is closing, there is nobody to tell.
    if (this.#socket?.readyState === WebSocket.OPEN) this.#socket.send(JSON.stringify(message))
  }
}

export const live = new Live()
