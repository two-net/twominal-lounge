import { SvelteMap } from 'svelte/reactivity'

/**
 * A spot on the shared picture, counted from the top left. Both numbers are parts of its width
 * and height, see {@link PARTS}, so it is the same spot in a window of any size (CUR-6).
 */
export type Point = readonly [x: number, y: number]

/** What the sharer lets happen on the share (CUR-5, CUR-7). See `src/marks.rs`. */
export interface Allowed {
  /** Whether the cursors of others show. That of the sharer always does. */
  cursors: boolean
  /** Whether anyone can draw, the sharer too. */
  drawing: boolean
  /** Whether lines stay until they are cleared, and do not fade. */
  keeps_lines: boolean
}

/** Someone on a share. Nobody else there has the same color (CUR-2). */
interface Member {
  username: string
  color: number
}

/** Tells a line from all others on a share. */
interface LineName {
  username: string
  line: number
}

/** What is new on a share. `src/marks.rs` says more about each of them. */
type Change =
  | {
      change: 'all'
      people: Member[]
      has_pointer: boolean
      request: number
      allowed: Allowed
      cursors: { username: string; at: Point }[]
      lines: (LineName & { color: number; points: Point[]; finished_ms_ago: number | null })[]
      last_line: number | null
    }
  | { change: 'people'; people: Member[] }
  | ({ change: 'allowed'; request: number } & Allowed)
  | { change: 'pointed'; username: string; at: Point | null }
  | ({ change: 'drawn'; points: Point[]; is_finished: boolean } & LineName)
  | { change: 'erased'; lines: LineName[] }

/** The same, and whose share it is on. */
export type Marked = { sharer: string } & Change

/** What this app tells the service about a share. */
export type Action =
  | { action: 'point'; at: Point | null }
  | { action: 'draw'; line: number; points: Point[]; is_finished: boolean }
  | { action: 'erase' }
  | { action: 'clear' }
  | ({ action: 'allow'; request: number } & Allowed)

/** The width and the height of every shared picture. The service has this too. */
export const PARTS = 10_000

/**
 * How long marks can wait for more, so that they travel together. This is part of the 150 ms
 * until others see them (PRF-1).
 */
const SEND_GAP_MS = 40

/** How long a line takes to fade out once its time is over. */
const FADE_OUT_MS = 200

/** Points that are nearer to the last one make no difference to a line. */
const MIN_STEP = 8

/** How many points the service takes at once, and in one line. It has these too. */
const MAX_POINTS_AT_ONCE = 100
const MAX_LINE_POINTS = 5000

/** Easy to tell apart, and dark enough for white text. The service gives out the first ones first. */
const colors = [
  ...['#d1242f', '#2563eb', '#1a7f37', '#9333ea', '#b35900', '#c2188b'],
  ...['#0e7490', '#80361b', '#1e2f6e', '#0f4400', '#62074e', '#1c1c1c'],
]

/** What a color of the service looks like. There can be any number of them (CUR-2). */
export function toCss(color: number): string {
  // This angle never leads to the same hue again, and to one far from the last.
  return colors[color] ?? `oklch(0.48 0.08 ${((color * 137.508) % 360).toFixed(3)})`
}

/** A line on a share. This can change with every frame, so Svelte does not watch it. */
export interface Line {
  username: string
  line: number
  color: number
  points: Point[]
  /** Not set while it is being drawn. */
  finishedAt?: number
}

/** The cursor of someone else, which glides to where they point. */
class Cursor {
  #from: Point
  #to: Point
  #since: number

  constructor(at: Point, now: number) {
    this.#from = this.#to = at
    this.#since = now
  }

  glideTo(at: Point, now: number) {
    this.#from = this.at(now)
    this.#to = at
    this.#since = now
  }

  /** As long as it takes until the next news, so that it never waits in between. */
  at(now: number): Point {
    const part = Math.min(Math.max((now - this.#since) / SEND_GAP_MS, 0), 1)
    const [from, to] = [this.#from, this.#to]
    return [from[0] + (to[0] - from[0]) * part, from[1] + (to[1] - from[1]) * part]
  }

  isGliding(now: number): boolean {
    return now - this.#since < SEND_GAP_MS
  }
}

/** What this needs from the live connection. */
interface Surroundings {
  /** Tells the service what the user does on the share of someone. */
  send: (sharer: string, action: Action) => void
  /** The name of the user. */
  username: () => string
  /** How long a finished line stays (CUR-5). */
  fadeSeconds: () => number
}

/** The cursors and lines on one share (CUR-1, CUR-3). */
export class Board {
  readonly sharer: string
  people = $state.raw<Member[]>([])
  /** Whether the shared picture has the pointer of the sharer on it already. */
  hasPointer = false
  allowed = $state.raw<Allowed>({ cursors: true, drawing: true, keeps_lines: false })
  /** The oldest one first. */
  lines: Line[] = []
  /** The cursors of others, by username. */
  cursors = new Map<string, Cursor>()
  /** Where the user points, if that is on the share. */
  at: Point | null = null
  /** Whether something looks different since the last call of {@link isStill}. */
  #hasChanged = true
  /** Where the user has pressed, until they move from there. */
  #start: Point | undefined
  /** The line that the user is drawing. */
  #mine: Line | undefined
  /** Those of its points that the service does not have yet. */
  #unsent: Point[] = []
  /** Where the user points, as far as the service knows. */
  #sentAt: Point | null = null
  /** How often the user has changed what is allowed. */
  #request = 0
  #lastSent = -Infinity
  #timer: ReturnType<typeof setTimeout> | undefined
  #surroundings: Surroundings

  constructor(sharer: string, surroundings: Surroundings) {
    this.sharer = sharer
    this.#surroundings = surroundings
  }

  get #username(): string {
    return this.#surroundings.username()
  }

  /** Whether the cursor of someone shows. */
  #showsCursor(username: string): boolean {
    return this.allowed.cursors || username === this.sharer
  }

  /** The color of someone on the share, for {@link toCss}. */
  colorOf(username: string): number {
    return this.people.find((member) => member.username === username)?.color ?? 0
  }

  /** The color of the user, for {@link toCss}. */
  get ownColor(): number {
    return this.colorOf(this.#username)
  }

  /** The user, if others see their cursor. */
  get me(): string | undefined {
    const username = this.#username
    return this.#isHere(username) && this.#showsCursor(username) ? username : undefined
  }

  receive(news: Change) {
    const now = performance.now()
    this.#hasChanged = true
    switch (news.change) {
      case 'all':
        this.#replace(news, now)
        break
      case 'people':
        this.people = news.people
        for (const username of this.cursors.keys()) {
          if (!this.#isHere(username)) this.cursors.delete(username)
        }
        for (const line of this.lines) {
          if (!this.#isHere(line.username)) line.finishedAt ??= now
        }
        break
      case 'allowed':
        if (this.#isLatest(news)) this.#allow(news, now)
        break
      case 'pointed':
        this.#point(news.username, news.at, now)
        break
      case 'drawn':
        this.#draw(news, now)
        break
      case 'erased': {
        const names = new Set(news.lines.map(nameOf))
        this.lines = this.lines.filter((line) => !names.has(nameOf(line)))
        // The user has to press again to draw another one.
        if (this.#mine && names.has(nameOf(this.#mine))) this.#drop()
        break
      }
    }
  }

  #isHere(username: string): boolean {
    return this.people.some((member) => member.username === username)
  }

  /** Whether this is still what the user wants, who may have changed it again since then. */
  #isLatest({ request }: { request: number }): boolean {
    return request >= this.#request
  }

  #replace(all: Change & { change: 'all' }, now: number) {
    this.people = all.people
    this.hasPointer = all.has_pointer
    if (this.#isLatest(all)) this.allowed = pick(all.allowed)
    this.cursors = new Map()
    this.#sentAt = null
    for (const { username, at } of all.cursors) {
      if (username === this.#username) this.#sentAt = at
      else this.cursors.set(username, new Cursor(at, now))
    }

    const own = this.lines.filter(({ username }) => username === this.#username)
    const lines = all.lines.map(({ username, line, color, points, finished_ms_ago }): Line => {
      const isOwn = username === this.#username
      // This app was the first to know about it, and can know more than the service does yet.
      const known = isOwn && own.find((other) => other.line === line)
      if (known) return known
      const finishedAt = finished_ms_ago === null ? undefined : now - finished_ms_ago
      // Nobody goes on with a line on another device.
      return { username, line, color, points, finishedAt: isOwn ? (finishedAt ?? now) : finishedAt }
    })
    const last = all.last_line ?? 0
    lastLine = Math.max(lastLine, last)
    // The service has not heard of these yet.
    this.lines = [...lines, ...own.filter(({ line }) => line > last)]
    if (this.#mine && !this.lines.includes(this.#mine)) this.#drop()
    if (!this.allowed.drawing) this.#finishAll(now)
    this.#sendSoon()
  }

  /** Nobody can draw any more, the user included. */
  #finishAll(now: number) {
    for (const line of this.lines) line.finishedAt ??= now
    this.#drop()
  }

  #allow(news: Allowed, now: number) {
    // Those that are fading out are gone, even if lines are kept from now on.
    this.lines = this.lines.filter((line) => !this.#hasFaded(line, now))
    const last = this.allowed
    this.allowed = pick(news)
    if (!news.cursors) {
      for (const username of this.cursors.keys()) {
        if (username !== this.sharer) this.cursors.delete(username)
      }
      this.#sentAt = null
    }
    if (last.keeps_lines && !news.keeps_lines) {
      for (const line of this.lines) if (line.finishedAt !== undefined) line.finishedAt = now
    }
    if (!news.drawing) this.#finishAll(now)
    this.#sendSoon()
  }

  #point(username: string, at: Point | null, now: number) {
    const cursor = this.cursors.get(username)
    if (!at) this.cursors.delete(username)
    else if (cursor) cursor.glideTo(at, now)
    else this.cursors.set(username, new Cursor(at, now))
  }

  #draw({ username, line: number, points, is_finished }: Change & { change: 'drawn' }, now: number) {
    const isIt = (line: Line) => line.line === number && line.username === username
    let line = this.lines.findLast(isIt)
    if (!line) {
      // Nobody draws two at once.
      for (const last of this.lines) if (last.username === username) last.finishedAt ??= now
      this.#forgetFaded(now)
      line = { username, line: number, color: this.colorOf(username), points: [] }
      this.lines.push(line)
    }
    line.points.push(...points)
    if (is_finished) line.finishedAt = now
    const last = points.at(-1)
    // Right at the end of the line, and not on the way there.
    if (last && this.#showsCursor(username)) this.cursors.set(username, new Cursor(last, now))
  }

  /** Whether the time of a line is over. */
  #hasFaded(line: Line, now: number): boolean {
    return this.opacity(line, now) < 1
  }

  /** How much of a line shows, from 0 to 1. */
  opacity({ finishedAt }: Line, now: number): number {
    if (this.allowed.keeps_lines || finishedAt === undefined) return 1
    const over = now - finishedAt - this.#surroundings.fadeSeconds() * 1000
    return Math.min(Math.max(1 - over / FADE_OUT_MS, 0), 1)
  }

  #forgetFaded(now: number) {
    this.lines = this.lines.filter((line) => this.opacity(line, now) > 0)
  }

  /** Whether everything looks the same as the last time. Call this for every picture. */
  isStill(now: number): boolean {
    const isMoving = [...this.cursors.values()].some((cursor) => cursor.isGliding(now))
    const isFading = this.lines.some((line) => this.#hasFaded(line, now))
    if (isFading) this.#forgetFaded(now)
    const isStill = !isMoving && !isFading && !this.#hasChanged
    // After the last step, there is one more picture to draw.
    this.#hasChanged = isMoving || isFading
    return isStill
  }

  /** The user points at a spot, or at nothing on the share any more. */
  pointAt(at: Point | null) {
    if (this.at === at) return
    this.at = at
    this.#hasChanged = true
    this.#sendSoon()
  }

  /** The user has pressed on a spot, and begins a line as soon as they move from there. */
  press(at: Point) {
    this.release()
    if (this.allowed.drawing) this.#start = at
  }

  /** The user has moved to these spots, and is still pressing. */
  drag(points: Point[]) {
    for (const point of points) {
      const from = this.#mine?.points.at(-1) ?? this.#start
      if (!from || Math.hypot(point[0] - from[0], point[1] - from[1]) < MIN_STEP) continue
      if (this.#mine && this.#mine.points.length >= MAX_LINE_POINTS) {
        this.release()
        this.#start = from
      }
      if (!this.#mine) this.#begin(from)
      this.#mine!.points.push(point)
      this.#unsent.push(point)
    }
    // Only now, so that the line is on its way at once.
    this.pointAt(points.at(-1) ?? this.at)
  }

  #begin(at: Point) {
    const username = this.#username
    const line = ++lastLine
    this.#mine = { username, line, color: this.colorOf(username), points: [at] }
    this.#unsent = [at]
    this.#start = undefined
    this.lines.push(this.#mine)
    this.#hasChanged = true
  }

  /** The user does not press any more, so the line is finished. */
  release() {
    this.#start = undefined
    if (!this.#mine) return
    this.#mine.finishedAt = performance.now()
    while (this.#unsent.length > MAX_POINTS_AT_ONCE) this.#sendPoints(false)
    this.#sendPoints(true)
    this.#mine = undefined
    this.#hasChanged = true
  }

  /** Forgets what the user is drawing, because the service has finished it, or has not taken it. */
  #drop() {
    this.#start = this.#mine = undefined
    this.#unsent = []
  }

  /** Takes away all lines of the user (CUR-7). The service then says which ones are gone. */
  erase() {
    this.release()
    this.#send({ action: 'erase' })
  }

  /** Takes away the lines of everyone. Only for the sharer, as all below. */
  clear() {
    this.release()
    this.#send({ action: 'clear' })
  }

  allow(change: Partial<Allowed>) {
    const allowed = { request: ++this.#request, ...this.allowed, ...change }
    // At once, or another change right after this one would not know about it.
    this.receive({ change: 'allowed', ...allowed })
    this.#send({ action: 'allow', ...allowed })
  }

  /** Sends what is new, unless something was sent a moment ago. Then this waits for more. */
  #sendSoon() {
    if (this.#timer !== undefined) return
    const wait = this.#lastSent + SEND_GAP_MS - performance.now()
    if (wait <= 0) return this.#sendNews()
    this.#timer = setTimeout(() => {
      this.#timer = undefined
      this.#sendNews()
    }, wait)
  }

  #sendNews() {
    // A line moves the cursor along.
    if (this.#mine && this.#unsent.length) {
      this.#sendPoints(false)
      if (this.#unsent.length) this.#sendSoon()
    } else if (this.at !== this.#sentAt && this.me) {
      this.#sentAt = this.at
      this.#send({ action: 'point', at: this.at })
    }
  }

  #sendPoints(isFinished: boolean) {
    const points = this.#unsent.splice(0, MAX_POINTS_AT_ONCE)
    this.#sentAt = points.at(-1) ?? this.#sentAt
    this.#send({ action: 'draw', line: this.#mine!.line, points, is_finished: isFinished })
  }

  #send(action: Action) {
    this.#lastSent = performance.now()
    this.#surroundings.send(this.sharer, action)
  }
}

/**
 * The number of the last line that the user has drawn on any share. The service does not take a
 * lower one, and says where to go on after a reload.
 */
let lastLine = 0

function nameOf({ username, line }: LineName): string {
  return `${username} ${line}`
}

/** Without what else is in the same message. */
function pick({ cursors, drawing, keeps_lines }: Allowed): Allowed {
  return { cursors, drawing, keeps_lines }
}

/**
 * The cursors and lines on all shares that the user is on, their own and those they see. None of
 * them is ever stored, and all are gone when the share ends (CUR-11).
 */
export class Marks {
  /** By the username of the sharer. */
  #boards = new SvelteMap<string, Board>()
  #surroundings: Surroundings

  constructor(surroundings: Surroundings) {
    this.#surroundings = surroundings
  }

  /** What is on the share of someone, once the service has told. */
  on(sharer: string): Board | undefined {
    return this.#boards.get(sharer)
  }

  /** Takes the latest news from the live connection. */
  receive({ sharer, ...news }: Marked) {
    let board = this.#boards.get(sharer)
    if (!board) {
      // The last news of a share that is over can still arrive.
      if (news.change !== 'all') return
      board = new Board(sharer, this.#surroundings)
    }
    board.receive(news)
    // After that, so that nobody sees it before everything is there.
    this.#boards.set(sharer, board)
  }

  /** Forgets every share but these. Call this when there is news about who shares something. */
  keepOnly(sharers: string[]) {
    for (const sharer of this.#boards.keys()) {
      if (!sharers.includes(sharer)) this.#boards.delete(sharer)
    }
  }

  /** Forgets everything, because the service starts over, or the visit has ended. */
  forget() {
    this.#boards.clear()
  }
}
