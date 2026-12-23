<script lang="ts">
  import { invoke } from '@tauri-apps/api/core'
  import { tick } from 'svelte'
  import type { Log } from './chat.svelte'
  import { isDesktop } from './elsewhere.svelte'
  import { findLinks } from './links'

  /** The messages of one chat. Everything in them is only ever text (SEC-6). */
  let { log, label, empty }: { log: Log; label: string; empty: string } = $props()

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
  /** The key of the oldest message until now. */
  let lastFirst: number | undefined

  // New messages must not move what the user is reading, and older ones come in above it.
  $effect.pre(() => {
    const first = log.messages[0]?.key
    if (!list) return
    const fromEnd = list.scrollHeight - list.scrollTop
    const isOlder = first !== lastFirst
    lastFirst = first
    tick().then(() => {
      if (isAtEnd) list.scrollTop = list.scrollHeight
      else if (isOlder) list.scrollTop = list.scrollHeight - fromEnd
    })
  })

  function noteScrolling() {
    // Browsers round these.
    isAtEnd = list.scrollHeight - list.scrollTop - list.clientHeight < 8
  }

  function timeOf(sentAt: string) {
    const date = new Date(sentAt)
    const isToday = date.toDateString() === new Date().toDateString()
    return (isToday ? time : dayAndTime).format(date)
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
    <button disabled={log.isLoading} onclick={() => log.load(true)}>Show older messages</button>
  {/if}
  {#each log.messages as { key, username, text, sent_at } (key)}
    <div class="message">
      <p class="author"><strong>{username}</strong> <time datetime={sent_at}>{timeOf(sent_at)}</time></p>
      <!-- Its own direction must not change the order of what is around it. -->
      <p class="text"><bdi
          >{#each findLinks(text) as part, index (index)}{#if part.url}<a
                href={part.url}
                target="_blank"
                rel="noopener noreferrer"
                onclick={(event) => openLink(event, part.url!)}>{part.text}</a
              >{:else}{part.text}{/if}{/each}</bdi
        ></p>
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
    outline: 3px solid Highlight;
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

  time {
    font-size: 0.8125rem;
  }

  button {
    display: block;
    margin: 0 auto 0.625rem;
  }
</style>
