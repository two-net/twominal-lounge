<script lang="ts">
  import { invoke } from '@tauri-apps/api/core'
  import { tick } from 'svelte'
  import type { Log } from './chat.svelte'
  import { isDesktop } from './elsewhere.svelte'
  import { keepFocus } from './focus'
  import { findLinks } from './links'
  import { live } from './live.svelte'
  import { appear } from './motion.svelte'
  import type { Reported } from './reports'

  /** The messages of one chat. Everything in them is only ever text (SEC-6). */
  let { log, label, empty, onreport }: {
    log: Log
    label: string
    empty: string
    /** The user wants to tell the admins about a message (MOD-2). */
    onreport: (message: Reported) => void
  } = $props()

  const time = new Intl.DateTimeFormat('en', { hour: 'numeric', minute: '2-digit' })
  const dayAndTime = new Intl.DateTimeFormat('en', {
    month: 'short',
    day: 'numeric',
    hour: 'numeric',
    minute: '2-digit',
  })

  let list: HTMLElement
  /** Whether the user sees the latest message. If so, it stays that way. */
  let isAtEnd = true
  /** The key of the message that the user may be about to delete. */
  let opened = $state<number>()
  let isDeleting = false

  // What the user is reading must not move when older messages come in above it, or when someone
  // deletes one there.
  $effect.pre(() => {
    const keys = new Set(log.messages.map(({ key }) => String(key)))
    if (!list) return
    const stays = (element: HTMLElement) => keys.has(element.dataset.key!)
    const elements = [...list.querySelectorAll<HTMLElement>('.message')]
    const top = list.getBoundingClientRect().top
    // The first one on the screen that is still there afterwards
    const anchor = isAtEnd
      ? undefined
      : elements.find((element) => stays(element) && element.getBoundingClientRect().bottom > top)
    const anchorTop = anchor?.getBoundingClientRect().top
    tick().then(() => {
      if (isAtEnd) list.scrollTop = list.scrollHeight
      else if (anchor) list.scrollTop += anchor.getBoundingClientRect().top - anchorTop!
    })
  })

  /** The message disappears when the service tells everyone. */
  async function remove(id: number, isOwn: boolean) {
    if (isDeleting) return
    isDeleting = true
    await log.delete(id, isOwn)
    isDeleting = false
  }

  function noteScrolling() {
    // Browsers round these.
    isAtEnd = list.scrollHeight - list.scrollTop - list.clientHeight < 8
  }

  function timeOf(sentAt: string) {
    const date = new Date(sentAt)
    const isToday = date.toDateString() === new Date().toDateString()
    return (isToday ? time : dayAndTime).format(date)
  }

  /** Which message a button is about, for screen readers. */
  function describe(username: string, sentAt: string) {
    const whose = username === live.username ? 'your message' : `the message of ${username}`
    return `${whose} from ${timeOf(sentAt)}`
  }

  /** The window of the desktop app only ever shows the lounge. */
  function openLink(event: MouseEvent, url: string) {
    if (!isDesktop) return
    event.preventDefault()
    invoke('open_link', { url }).catch(() => {})
  }
</script>

<!-- The arrow keys only scroll in here if it can have the focus. -->
<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
<div
  class="log"
  role="log"
  aria-label={label}
  tabindex="0"
  onscroll={noteScrolling}
  {@attach keepFocus(() => list)}
  {@attach (element) => {
    list = element
    list.scrollTop = list.scrollHeight
    // The panel can also change its size.
    const observer = new ResizeObserver(() => {
      if (isAtEnd) list.scrollTop = list.scrollHeight
    })
    observer.observe(element)
    return () => observer.disconnect()
  }}
>
  {#if log.hasMore}
    <button class="older" aria-disabled={log.isLoading} onclick={() => log.load(true)}>Show older messages</button>
  {/if}
  {#each log.messages as { key, id, username, text, sent_at } (key)}
    <div class="message" data-key={key} in:appear={{ y: 6 }}>
      <div class="author">
        <p><strong>{username}</strong> <time datetime={sent_at}>{timeOf(sent_at)}</time></p>
        <!-- Nobody stores nearby messages, so there is nothing to delete or to report. -->
        {#if id !== null}
          <div class="tools">
            {#if username !== live.username}
              <button onclick={() => onreport({ username, message: { id, text } })}>
                Report<span class="for-screen-readers">{` ${describe(username, sent_at)}`}</span>
              </button>
            {/if}
            <!-- Admins can also delete what others have written (MOD-4). -->
            {#if username === live.username || live.isAdmin}
              <button
                aria-expanded={key === opened}
                onclick={() => (opened = key === opened ? undefined : key)}
              >
                Delete<span class="for-screen-readers">{` ${describe(username, sent_at)}`}</span>
              </button>
            {/if}
          </div>
        {/if}
      </div>
      <!-- Its own direction must not change the order of what is around it. -->
      <p class="text"><bdi
          >{#each findLinks(text) as part, index (index)}{#if part.url}<a
                href={part.url}
                target="_blank"
                rel="noopener noreferrer"
                onclick={(event) => openLink(event, part.url!)}>{part.text}</a
              >{:else}{part.text}{/if}{/each}</bdi
        ></p>
      {#if id !== null && key === opened}
        <div class="actions" {@attach (element) => element.scrollIntoView({ block: 'nearest' })}>
          <span>You cannot get it back.</span>
          <button onclick={() => remove(id, username === live.username)}>Delete for everyone</button>
        </div>
      {/if}
    </div>
  {:else}
    <p>{log.isLoading ? 'Loading…' : empty}</p>
  {/each}
</div>

<style>
  .log {
    flex: 1 0 8rem;
    padding: 0.5rem 0.75rem;
    overflow-y: auto;
    /* The script does this in every browser. */
    overflow-anchor: none;
    border-block: 1px solid color-mix(in srgb, currentColor 20%, transparent);
    overflow-wrap: anywhere;
  }

  /* Inside, because the panel cuts off what is around it. */
  .log:focus-visible {
    outline-offset: -3px;
  }

  .message {
    margin-bottom: 0.625rem;
  }

  p {
    margin: 0;
  }

  .text {
    white-space: pre-wrap;
  }

  time,
  .message button,
  .actions {
    font-size: 0.8125rem;
  }

  .author,
  .actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 0.25rem 0.5rem;
  }

  .actions {
    margin-top: 0.25rem;
  }

  .tools {
    display: flex;
    gap: 0.25rem;
  }

  /* Smaller than others, because there can be many, but still large enough to hit (ACS-1). */
  .message button {
    min-height: 1.5rem;
    padding: 0.125rem 0.5rem;
  }

  .older {
    display: block;
    margin: 0 auto 0.625rem;
  }
</style>
