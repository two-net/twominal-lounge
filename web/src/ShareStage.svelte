<script lang="ts">
  import { tick } from 'svelte'
  import { live } from './live.svelte'
  import { appear } from './motion.svelte'
  import SharePicture from './SharePicture.svelte'

  /**
   * The shares of everyone who the user is connected to, and their own (CUR-9). On desktop, they
   * see that on the real screen instead (CUR-8). One is large and the others are small (SHR-2).
   */

  const { marks, voice } = live
  const { compare } = new Intl.Collator('en')

  interface Share {
    username: string
    isOwn: boolean
    stream: MediaStream | undefined
  }

  let own = $derived.by((): Share[] => {
    const { share, hasPreview } = voice
    if (!share || !hasPreview) return []
    return [{ username: live.username, isOwn: true, stream: new MediaStream([share.track]) }]
  })
  let sharers = $derived([
    ...own,
    ...voice.connections
      .filter((other) => other.has_share)
      .map(({ username, slot }): Share => {
        return { username, isOwn: false, stream: voice.sharePictures[slot] }
      }),
  ])
  let large = $derived(sharers.find(({ username }) => username === voice.largeShare))
  let board = $derived(large && marks.on(large.username))
  /** In the order of the people list, which does not change with every step. */
  let others = $derived(
    sharers
      .filter((other) => other !== large)
      .sort((a, b) => compare(a.username, b.username)),
  )
  let stage = $state<HTMLElement>()
  let fullScreenButton = $state<HTMLElement>()
  let isFullScreen = $state(false)

  async function enlarge(username: string, button: HTMLElement) {
    const hadFocus = document.activeElement === button
    voice.enlarge(username)
    await tick()
    // The button is gone, and this one belongs to the same share now.
    if (hadFocus) fullScreenButton?.focus()
  }

  function toggleFullScreen() {
    // If the browser does not want to, the user sees that nothing happens.
    const change = isFullScreen ? document.exitFullscreen() : stage?.requestFullscreen()
    change?.catch(() => {})
  }
</script>

<svelte:document
  onfullscreenchange={() => (isFullScreen = !!stage && document.fullscreenElement === stage)}
/>

{#if large}
  <!-- A click must not take the focus from the map, or the keys would stop. -->
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <section aria-label="Shares" onmousedown={(event) => event.preventDefault()} in:appear>
    <div class="large" bind:this={stage}>
      <SharePicture
        stream={large.stream}
        {board}
        label={large.isOwn ? 'Your share' : `Share of ${large.username}`}
        isLarge
      />
      <div class="bar">
        <span class="name">
          {large.isOwn ? 'Your share, as others see it.' : `Shared by ${large.username}.`}
          {#if board}
            {board.allowed.drawing ? 'Press and drag on it to draw.' : 'Drawing is turned off.'}
          {/if}
        </span>
        <button onclick={() => board?.erase()}>Erase my lines</button>
        <button bind:this={fullScreenButton} onclick={toggleFullScreen}>
          {isFullScreen ? 'Leave full screen' : 'Full screen'}
        </button>
      </div>
    </div>
    {#if others.length}
      <!-- Safari only calls it a list with this role, because it has no bullets. -->
      <ul role="list" aria-label="Other shares">
        {#each others as { username, isOwn, stream } (username)}
          <li>
            <button
              class="small"
              aria-label="Show {isOwn ? 'your share' : `the share of ${username}`} large"
              onclick={(event) => enlarge(username, event.currentTarget)}
            >
              <SharePicture {stream} board={marks.on(username)} />
              <span class="name">{isOwn ? 'Your share' : username}</span>
            </button>
          </li>
        {/each}
      </ul>
    {/if}
  </section>
{/if}

<style>
  section {
    display: flex;
    /* Everything that the map below it leaves */
    flex: 1 1 0;
    min-height: 0;
    background: #211c2b;
    color: #fff;
  }

  .large {
    display: flex;
    flex-direction: column;
    flex: 1;
    min-width: 0;
    background: #211c2b;
  }

  .large > :global(.picture) {
    flex: 1;
    min-height: 0;
  }

  .bar {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 0.75rem;
    padding: 0.25rem 0.5rem;
  }

  .name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  ul {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
    width: clamp(7rem, 14vw, 12rem);
    box-sizing: border-box;
    margin: 0;
    padding: 0.5rem;
    overflow-y: auto;
    list-style: none;
  }

  .small {
    display: block;
    width: 100%;
    padding: 0;
    border: 1px solid #8b8399;
    border-radius: 0.5rem;
    overflow: hidden;
    background: #000;
    color: #fff;
    cursor: pointer;
  }

  .small > :global(.picture) {
    aspect-ratio: 16 / 9;
  }

  .small .name {
    display: block;
    padding: 0.125rem 0.375rem;
    background: #211c2b;
    font-size: 0.75rem;
  }
</style>
