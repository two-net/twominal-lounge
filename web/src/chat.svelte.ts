import { SvelteMap } from 'svelte/reactivity'
import { notifications } from './notifications.svelte'
import { post } from './post'

/** What someone has written. The service has the same types in `src/chat.rs`. */
export interface Said {
  /** Later messages have higher ones. Nearby messages have none, because nobody stores them. */
  id: number | null
  username: string
  /** Can contain anything, so only ever show it as text (SEC-6). */
  text: string
  sent_at: string
}

/** A new message, and the chat that it belongs to. */
export type Delivery = Said &
  ({ chat: 'lounge' | 'nearby' } | { chat: 'direct'; /** The other one of the two. */ with: string })

/** A lounge or direct message that its author or an admin has deleted (CHT-6, MOD-4). */
export interface Deletion {
  id: number
  is_direct: boolean
}

/** Someone who the user has exchanged direct messages with. */
export interface Conversation {
  username: string
  /** The ID of the latest message. */
  latest: number
  /** How many messages the user has not read yet (CHT-7). */
  unread: number
}

/** The kinds of chat (CHT-1). */
export type ChatName = 'lounge' | 'nearby' | 'direct'

type To = { chat: 'lounge' | 'nearby' } | { chat: 'direct'; username: string }

/** The answer of the service to a request for older messages. */
interface History {
  with: string | null
  messages: Said[]
  has_more: boolean
}

/** The longest message, in characters (CHT-3). The service refuses longer ones. */
export const MAX_LENGTH = 500

/** More than anyone reads. Beyond this, the oldest ones have to be loaded again. */
const MOST_MESSAGES = 1000

/** How long a bubble shows: longer for a long message, but not for too long. */
const BUBBLE_MS = { shortest: 5000, perCharacter: 40, longest: 10_000 }

/** Counts as the service does. An emoji is often longer for JavaScript. */
export function lengthOf(text: string): number {
  return [...text.trim()].length
}

/** The messages of one chat, and what the user is about to add. */
export class Log {
  readonly to: To
  /** The oldest one comes first. Each has a key of its own. */
  messages = $state.raw<(Said & { key: number })[]>([])
  /** Whether the service has older ones. */
  hasMore = $state(false)
  /** Not set until the latest messages are here. Nearby messages are never loaded. */
  isLoaded = $state(false)
  isLoading = $state(false)
  /** Why something did not work. */
  problem = $state('')
  /** Each chat has its own, so nothing goes to someone else by accident. */
  draft = $state('')
  isSending = $state(false)
  #count = 0
  /** Whether what is being loaded may miss something by now. */
  #isStale = false
  /** The IDs of messages that are gone, but can still be in what is being loaded. */
  #deleted: ReadonlySet<number>

  constructor(to: To, deleted: ReadonlySet<number>) {
    this.to = to
    this.#deleted = deleted
  }

  /** Adds messages wherever they belong. Those that are here already do not change. */
  add(messages: Said[]) {
    const all = new Map(this.messages.map((message) => [message.key, message]))
    for (const message of messages) {
      if (message.id !== null && this.#deleted.has(message.id)) continue
      const key = message.id ?? ++this.#count
      all.set(key, { ...message, key })
    }
    this.messages = [...all.values()].sort((a, b) => a.key - b.key)
  }

  /** Adds a new message, and forgets old ones if there are too many. */
  receive(message: Said) {
    this.add([message])
    if (this.messages.length <= MOST_MESSAGES) return
    this.messages = this.messages.slice(-MOST_MESSAGES / 2)
    this.hasMore = this.to.chat !== 'nearby'
  }

  remove(id: number) {
    if (!this.messages.some((message) => message.id === id)) return
    this.messages = this.messages.filter((message) => message.id !== id)
  }

  /** Loads the latest messages, or those from before the ones that are here. */
  async load(isOlder = false): Promise<boolean> {
    if (this.isLoading) {
      if (!isOlder) this.#isStale = true
      return false
    }
    this.isLoading = true
    this.#isStale = false
    this.problem = ''
    const before = isOlder ? this.messages[0]?.key : undefined
    const last = isOlder ? [] : this.messages
    const username = this.to.chat === 'direct' ? this.to.username : undefined
    const { problem, answer } = await post('/chat/history', { with: username, before })
    this.isLoading = false
    if (this.#isStale) return this.load()
    this.problem = problem
    if (problem) return false
    this.take(answer as History, last)
    return true
  }

  /**
   * Adds what the service has sent. That replaces the last messages, if they were here before
   * the app asked for the latest ones. While the connection was lost, some of them can have been
   * deleted, and there can be some missing after them.
   */
  take({ messages, has_more }: History, last: Said[] = []) {
    const lastIds = new Set(last.map(({ id }) => id))
    this.messages = this.messages.filter(({ id }) => !lastIds.has(id))
    this.hasMore = has_more
    this.isLoaded = true
    this.add(messages)
  }

  async send() {
    const text = this.draft
    if (this.isSending || !text.trim()) return
    this.isSending = true
    this.problem = ''
    const { problem } = await post('/chat/send', { ...this.to, text })
    this.isSending = false
    this.problem = problem
    // Everyone gets the message over the live connection, and so does this app.
    if (!problem) this.draft = ''
  }

  /** Deletes a message for everyone. Only admins can do that with those of others (CHT-6, MOD-4). */
  async delete(id: number, isOwn: boolean) {
    this.problem = ''
    const { problem } = await post(isOwn ? '/chat/delete' : '/admin/delete-message', { id })
    // As for a new message, this app hears about it with everyone else.
    this.problem = problem
  }
}

/** What this needs from the live connection. */
interface Surroundings {
  /** The name of the user. */
  username: () => string
  /** Whether the user does not want to be disturbed. */
  isQuiet: () => boolean
}

/** Everything that people write to each other. */
export class Chat {
  /** Whether the chat is on the screen. */
  isOpen = $state(false)
  /** Which kind of chat is in front. */
  name = $state<ChatName>('lounge')
  /** The other person in the direct chat in front. Without one, there is a list to choose from. */
  partner = $state<string>()
  /** The latest one comes first. */
  conversations = $state.raw<Conversation[]>([])
  /** Tells screen readers about a new direct message. They only notice it if the text changes. */
  news = $state('')
  /** How many direct messages the user has not read yet. */
  unread = $derived(this.conversations.reduce((sum, { unread }) => sum + unread, 0))
  /** The IDs of all messages that were deleted during this visit. No other gets the same one. */
  #deleted = new Set<number>()
  #lounge = $state.raw(this.#newLog({ chat: 'lounge' }))
  #nearby = $state.raw(this.#newLog({ chat: 'nearby' }))
  /** By username. Only those that the user has opened during this visit. */
  #direct = new SvelteMap<string, Log>()
  /** The messages of the chat in front. */
  log = $derived(this.#logInFront())
  /** What people have just said nearby, by username (CHT-2). */
  #bubbles = new Map<string, { text: string; until: number }>()
  /** Whose messages these are. */
  #owner = ''
  #isLoading = false
  /** Whether something has happened that the list on its way may not know about. */
  #hasChanged = false
  #surroundings: Surroundings

  constructor(surroundings: Surroundings) {
    this.#surroundings = surroundings
  }

  /**
   * Loads what the service has stored. Call this whenever the live connection starts, or starts
   * over, because everything new comes over that from then on.
   */
  start() {
    const username = this.#surroundings.username()
    if (this.#owner !== username) this.forget()
    this.#owner = username
    this.#lounge.load()
    this.#loadConversations()
    // The others are loaded when the user opens them again. Drafts stay.
    for (const log of this.#direct.values()) log.isLoaded = false
    if (this.name === 'direct' && this.partner) this.#loadDirect(this.partner)
  }

  /** Forgets everything, because someone else may use this device next. */
  forget() {
    this.#owner = ''
    this.isOpen = false
    this.name = 'lounge'
    this.partner = undefined
    this.conversations = []
    this.news = ''
    this.#deleted.clear()
    this.#lounge = this.#newLog({ chat: 'lounge' })
    this.#nearby = this.#newLog({ chat: 'nearby' })
    this.#direct.clear()
    this.#bubbles.clear()
  }

  /** Takes a new message from the live connection. */
  receive(message: Delivery) {
    switch (message.chat) {
      case 'lounge':
        this.#lounge.receive(message)
        break
      case 'nearby':
        this.#nearby.receive(message)
        this.#showBubble(message)
        break
      case 'direct':
        this.#direct.get(message.with)?.receive(message)
        this.#receiveDirect(message.with, message)
        break
    }
  }

  /** Takes away a message that its author or an admin has deleted (CHT-6, MOD-4). */
  remove({ id, is_direct }: Deletion) {
    this.#deleted.add(id)
    if (!is_direct) return this.#lounge.remove(id)
    for (const log of this.#direct.values()) log.remove(id)
    notifications.close(id)
    // Only the service knows whether it was unread, and which one is the latest now.
    this.#loadConversations()
  }

  /**
   * Shows what the service has for the lounge now that the user has blocked someone, or has undone
   * that. It leaves out what those who are blocked have written (MOD-1).
   */
  followBlock(username: string) {
    this.#bubbles.delete(username)
    this.#lounge.load()
  }

  /** Opens a kind of chat, or the last one. */
  open(name = this.name) {
    this.isOpen = true
    this.name = name
    const { partner } = this
    // It can miss something if the connection was lost while another chat was in front.
    if (name === 'direct' && partner && !this.#direct.get(partner)?.isLoaded) {
      this.#loadDirect(partner)
    }
    this.look()
  }

  close() {
    this.isOpen = false
  }

  /** Opens the direct chat with someone. */
  openDirect(username: string) {
    this.partner = username
    if (!this.#direct.has(username)) this.#direct.set(username, this.#newDirect(username))
    this.open('direct')
  }

  /**
   * Opens the direct chat with someone by a name that the user has typed. If nobody has it,
   * this returns what to tell them.
   */
  async find(name: string): Promise<string> {
    const owner = this.#owner
    const { problem, answer } = await post('/chat/history', { with: name })
    if (problem || this.#owner !== owner) return problem
    const history = answer as History
    // As its owner writes it
    const username = history.with!
    // One that is here already knows more, or is loaded again.
    if (!this.#direct.has(username)) {
      const log = this.#newDirect(username)
      log.take(history)
      this.#direct.set(username, log)
    }
    this.openDirect(username)
    return ''
  }

  /** Goes back to the list of direct chats. */
  leaveDirect() {
    this.partner = undefined
  }

  /** Notes that the user has read what is on the screen. Call this when they come back to it. */
  look() {
    const { partner } = this
    if (!partner || !this.#isLookingAt(partner) || !this.#direct.get(partner)?.isLoaded) return
    const conversation = this.conversations.find(({ username }) => username === partner)
    if (conversation?.unread) this.#markRead(conversation)
  }

  /** What shows above an avatar now. */
  bubble(username: string, now: number): string | undefined {
    const bubble = this.#bubbles.get(username)
    if (bubble && bubble.until <= now) this.#bubbles.delete(username)
    return this.#bubbles.get(username)?.text
  }

  #logInFront(): Log | undefined {
    if (this.name === 'lounge') return this.#lounge
    if (this.name === 'nearby') return this.#nearby
    return this.partner ? this.#direct.get(this.partner) : undefined
  }

  #isLookingAt(username: string): boolean {
    const isInFront = this.isOpen && this.name === 'direct' && this.partner === username
    return isInFront && document.hasFocus() && !document.hidden
  }

  #receiveDirect(partner: string, { id, username, text }: Said) {
    this.#hasChanged = true
    const last = this.conversations.find((conversation) => conversation.username === partner)
    // It can be here already if the list was loaded a moment ago.
    if (last && last.latest >= id!) return
    const isMine = username === this.#surroundings.username()
    const conversation = {
      username: partner,
      latest: id!,
      unread: (last?.unread ?? 0) + (isMine ? 0 : 1),
    }
    const others = this.conversations.filter((other) => other !== last)
    this.conversations = [conversation, ...others]
    if (isMine) return
    if (this.#isLookingAt(partner)) return this.look()
    const { unread } = conversation
    this.news = `${unread === 1 ? 'New message' : `${unread} new messages`} from ${partner}.`
    notifications.show({
      id: id!,
      title: partner,
      body: text,
      isSilent: this.#surroundings.isQuiet(),
      onclick: () => {
        // Someone else can have signed in since then.
        if (this.conversations.some((other) => other.username === partner)) this.openDirect(partner)
      },
    })
  }

  async #markRead(conversation: Conversation) {
    const { username, latest } = conversation
    this.conversations = this.conversations.map((other) =>
      other === conversation ? { ...other, unread: 0 } : other,
    )
    this.news = ''
    // If this fails, they are new again the next time that the app loads them.
    await post('/chat/read', { username, up_to: latest })
    this.#hasChanged = true
  }

  async #loadDirect(username: string) {
    if (await this.#direct.get(username)?.load()) this.look()
  }

  async #loadConversations() {
    // The one that is on its way starts over.
    this.#hasChanged = true
    if (this.#isLoading) return
    this.#isLoading = true
    while (this.#hasChanged) {
      this.#hasChanged = false
      const { problem, answer } = await post('/chat/conversations', {})
      if (problem) break
      if (!this.#hasChanged) this.conversations = answer as Conversation[]
    }
    this.#isLoading = false
    this.look()
  }

  #showBubble({ username, text }: Said) {
    const { shortest, perCharacter, longest } = BUBBLE_MS
    const ms = Math.min(shortest + text.length * perCharacter, longest)
    this.#bubbles.set(username, { text, until: performance.now() + ms })
  }

  #newLog(to: To): Log {
    return new Log(to, this.#deleted)
  }

  #newDirect(username: string): Log {
    return this.#newLog({ chat: 'direct', username })
  }
}
