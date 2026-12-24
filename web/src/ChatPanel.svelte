<script lang="ts">
  import { tick } from 'svelte'
  import ChatLog from './ChatLog.svelte'
  import { lengthOf, MAX_LENGTH, type ChatName } from './chat.svelte'
  import { keepFocus } from './focus'
  import { live } from './live.svelte'
  import { appear } from './motion.svelte'
  import { notifications } from './notifications.svelte'
  import type { Reported } from './reports'
  import { statuses } from './status'

  /** Writes to everyone, to the people nearby, or to one person (CHT-1). */
  let { id, onleave, onreport, onclose }: {
    id: string
    /** The user wants to go on with the keys of the map. */
    onleave: () => void
    /** The user wants to tell the admins about a message (MOD-2). */
    onreport: (message: Reported) => void
    onclose: () => void
  } = $props()

  const { chat, voice } = live

  const kinds: { name: ChatName; label: string }[] = [
    { name: 'lounge', label: 'Lounge' },
    { name: 'nearby', label: 'Nearby' },
    { name: 'direct', label: 'Direct' },
  ]

  /** From here on, a counter shows how much room is left. */
  const COUNT_FROM = MAX_LENGTH - 100

  let log = $derived(chat.log)
  let length = $derived(lengthOf(log?.draft ?? ''))
  /** The status of the other person in a direct chat. Without one, they are offline. */
  let partnerStatus = $derived(
    live.people.find(({ username }) => username === chat.partner)?.status,
  )
  let partnerNews = $derived(
    partnerStatus
      ? `${chat.partner} is in the lounge: ${statuses[partnerStatus].label}.`
      : `${chat.partner} is offline, and will find your messages later.`,
  )
  /** Whether the user has blocked the other person in the direct chat in front. */
  let hasBlocked = $derived(chat.name === 'direct' && live.blocked.has(chat.partner ?? ''))
  let isAlone = $derived(chat.name === 'nearby' && !voice.connections.length)
  let hint = $derived.by(() => {
    if (chat.name === 'lounge') return 'Everyone in the lounge can read this.'
    if (chat.name === 'nearby') {
      return isAlone
        ? 'You are connected to nobody now. Walk up to someone to write to them here.'
        : 'Only the people you are connected to get this. It is not stored.'
    }
    return hasBlocked ? `You have blocked ${chat.partner}. Unblock them to write to them.` : partnerNews
  })

  let name = $state('')
  let nameProblem = $state('')
  let isFinding = $state(false)
  /** Why someone was not blocked or unblocked, and who. */
  let blockProblem = $state({ username: '', text: '' })
  let isBlocking = false

  let section: HTMLElement
  let field: HTMLTextAreaElement | undefined

  /** Where the user can type, or choose someone. */
  const start = () => field ?? section.querySelector<HTMLElement>('.entry, .find input')

  export function focus() {
    start()?.focus()
  }

  // Also when a notification or the people list opens another chat.
  $effect(() => {
    void [chat.partner]
    tick().then(focus)
  })

  function choose(kind: ChatName) {
    // A second click leads back to the list.
    if (kind === 'direct' && chat.name === 'direct') chat.leaveDirect()
    chat.open(kind)
  }

  async function find(event: SubmitEvent) {
    event.preventDefault()
    if (isFinding || !name.trim()) return
    isFinding = true
    nameProblem = await chat.find(name.trim())
    isFinding = false
    if (!nameProblem) name = ''
  }

  async function toggleBlock(username: string) {
    if (isBlocking) return
    isBlocking = true
    blockProblem = { username, text: await live.setBlock(username, !live.blocked.has(username)) }
    isBlocking = false
  }

  function press(event: KeyboardEvent) {
    // Then the key belongs to whatever helps the user type, such as for Japanese.
    if (event.key !== 'Escape' || event.isComposing) return
    event.preventDefault()
    onleave()
  }

  function pressInField(event: KeyboardEvent) {
    // Safari has already finished composing here, and only the old code tells.
    const isComposing = event.isComposing || event.keyCode === 229
    if (event.key !== 'Enter' || event.shiftKey || isComposing) return
    event.preventDefault()
    if (!event.repeat && !hasBlocked) log?.send()
  }
</script>

<svelte:window onfocus={() => chat.look()} />
<svelte:document onvisibilitychange={() => chat.look()} />

<!-- Everything that can have the focus in here is a button or a field. This only adds a key. -->
<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<section
  {id}
  aria-labelledby="chat-title"
  onkeydown={press}
  in:appear={{ x: 16 }}
  {@attach (element) => {
    section = element
  }}
  {@attach keepFocus(start)}
>
  <header>
    <h2 id="chat-title">Chat</h2>
    <button onclick={onclose}>Close<span class="for-screen-readers"> the chat</span></button>
  </header>
  <nav aria-label="Kinds of chat">
    {#each kinds as { name, label } (name)}
      <button aria-current={chat.name === name ? 'true' : undefined} onclick={() => choose(name)}>
        {label}{#if name === 'direct' && chat.unread}{` (${chat.unread}`}<span
            class="for-screen-readers">{' unread'}</span
          >){/if}
      </button>
    {/each}
  </nav>

  {#if chat.name === 'direct'}
    {#if notifications.canAsk}
      <div class="ask">
        <p>Do you want a notification when someone writes to you?</p>
        <button onclick={() => notifications.ask()}>Allow notifications</button>
        <button onclick={() => notifications.turn(false)}>No</button>
      </div>
    {/if}
    {#if chat.partner}
      <div class="partner">
        <button onclick={() => chat.leaveDirect()}>All direct chats</button>
        <h3>{chat.partner}</h3>
        <button onclick={() => toggleBlock(chat.partner!)}>
          {hasBlocked ? 'Unblock' : 'Block'}<span class="for-screen-readers">{` ${chat.partner}`}</span>
        </button>
      </div>
      <p role="alert">{blockProblem.username === chat.partner ? blockProblem.text : ''}</p>
    {/if}
  {/if}

  {#if log}
    {#key log}
      <ChatLog
        {log}
        label={chat.partner && chat.name === 'direct' ? `Chat with ${chat.partner}` : `${chat.name} chat`}
        empty="There are no messages yet."
        {onreport}
      />
      <form
        onsubmit={(event) => {
          event.preventDefault()
          if (!hasBlocked) log.send()
          // The button is disabled as soon as there is nothing more to send.
          field?.focus()
        }}
      >
        <label for="chat-field" class="for-screen-readers">Your message</label>
        <textarea
          id="chat-field"
          rows="2"
          dir="auto"
          autocomplete="off"
          placeholder="Write a message"
          aria-describedby="chat-hint"
          readonly={log.isSending}
          bind:value={log.draft}
          onkeydown={pressInField}
          {@attach (element) => {
            field = element
            return () => (field = undefined)
          }}
        ></textarea>
        <button disabled={isAlone || hasBlocked || !length || length > MAX_LENGTH}>Send</button>
      </form>
      {#if chat.name === 'direct'}
        <p class="for-screen-readers" role="status">{hasBlocked ? hint : partnerNews}</p>
      {/if}
      <p id="chat-hint" class="hint">{hint} Enter sends, and Shift+Enter starts a new line.</p>
      <p role="status">
        {#if length > MAX_LENGTH}
          This is {length - MAX_LENGTH} characters too long.
        {:else if length >= COUNT_FROM}
          {MAX_LENGTH - length} characters left.
        {/if}
      </p>
      <p role="alert">{log.problem}</p>
      {#if log.problem && !log.isLoaded && log.to.chat !== 'nearby'}
        <button onclick={() => log.load()}>Load the messages again</button>
      {/if}
    {/key}
  {:else}
    <!-- Safari only calls it a list with this role, because it has no bullets. -->
    <ul role="list" aria-label="Direct chats">
      {#each chat.conversations as { username, unread } (username)}
        <li>
          <button class="entry" onclick={() => chat.openDirect(username)}>
            <strong>{username}</strong>
            {#if unread}<strong>{unread} unread</strong>{/if}
          </button>
        </li>
      {:else}
        <li class="nobody">You have no direct chats yet.</li>
      {/each}
    </ul>
    <form class="find" onsubmit={find}>
      <label for="chat-name">Write to someone, also if they are offline</label>
      <input
        id="chat-name"
        placeholder="Username"
        autocomplete="off"
        autocapitalize="none"
        spellcheck="false"
        bind:value={name}
      />
      <button disabled={!name.trim()} aria-disabled={isFinding}>Open chat</button>
    </form>
    <p role="alert">{nameProblem}</p>
  {/if}
</section>

<style>
  section {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
    width: 21rem;
    max-width: 50%;
    box-sizing: border-box;
    padding-block: 0.75rem;
    /* In a small window, there is not enough room for everything. */
    overflow-y: auto;
    border-inline-start: 1px solid GrayText;
  }

  /* Below the map, and not beside it. */
  @media (max-width: 40rem) {
    section {
      flex: 0 0 26rem;
      width: auto;
      max-width: none;
      border-block-start: 1px solid GrayText;
      border-inline-start: 0;
    }
  }

  section > * {
    flex-shrink: 0;
  }

  section > :global(:not(.log, ul)) {
    margin-inline: 0.75rem;
  }

  header,
  .partner,
  .ask {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.5rem;
  }

  header {
    justify-content: space-between;
  }

  .ask p {
    flex-basis: 100%;
  }

  h2,
  h3 {
    margin: 0;
    font-size: 1.25rem;
    overflow-wrap: anywhere;
  }

  h3 {
    font-size: 1rem;
  }

  nav {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 0.25rem;
  }

  nav button {
    padding-inline: 0.25rem;
  }

  /* The line shows which one it is without any color. */
  [aria-current] {
    font-weight: bold;
    text-decoration: underline 2px;
    text-underline-offset: 0.25em;
  }

  form {
    display: flex;
    gap: 0.5rem;
  }

  .find {
    flex-wrap: wrap;
  }

  .find label {
    flex-basis: 100%;
  }

  textarea,
  input {
    flex: 1;
    min-width: 0;
    box-sizing: border-box;
    padding: 0.375rem 0.5rem;
    font: inherit;
  }

  textarea {
    resize: none;
  }

  /* The usual gray is hard to read on a dark page. */
  ::placeholder {
    color: color-mix(in srgb, currentColor 75%, transparent);
    opacity: 1;
  }

  p {
    margin: 0;
  }

  .hint {
    font-size: 0.875rem;
  }

  [role='status'],
  [role='alert'] {
    font-weight: bold;
  }

  /* Still there for screen readers, which only notice a change to what they know. */
  [role='status']:empty,
  [role='alert']:empty {
    margin-top: -0.5rem;
  }

  ul {
    flex: 1 0 6rem;
    margin: 0;
    padding: 0;
    overflow-y: auto;
    list-style: none;
  }

  li {
    border-top: 1px solid color-mix(in srgb, currentColor 20%, transparent);
    overflow-wrap: anywhere;
  }

  .nobody {
    padding: 0.5rem 0.75rem;
  }

  .entry {
    display: flex;
    justify-content: space-between;
    gap: 0.5rem;
    width: 100%;
    padding: 0.5rem 0.75rem;
    border: 0;
    background: none;
    color: inherit;
    text-align: start;
    cursor: pointer;
  }

  .entry:hover {
    background: color-mix(in srgb, currentColor 10%, transparent);
  }

  /* Inside, because the list cuts off what is around it. */
  .entry:focus-visible {
    outline-offset: -3px;
  }
</style>
