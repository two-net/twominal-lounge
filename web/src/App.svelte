<script lang="ts">
  import { invoke } from '@tauri-apps/api/core'
  import BannedPage from './BannedPage.svelte'
  import DeviceCheck from './DeviceCheck.svelte'
  import { isDesktop } from './elsewhere.svelte'
  import FirstVisit from './FirstVisit.svelte'
  import { keepFocus } from './focus'
  import { live } from './live.svelte'
  import Lounge from './Lounge.svelte'
  import { appMotion } from './motion.svelte'
  import SignIn from './SignIn.svelte'

  /** Whether the last account that was signed in here has just been deleted. */
  let isDeleted = $state(false)

  live.start()

  $effect(() => {
    if (live.status === 'connected' || live.status === 'in_line') isDeleted = false
  })

  // The splash screen of the desktop app stays until there is something to see here (SPL-3).
  $effect(() => {
    if (isDesktop && live.status !== 'connecting') invoke('finish_launch').catch(() => {})
  })

  // For the styles, which must not ask the device by themselves.
  $effect(() => {
    document.documentElement.toggleAttribute('data-reduced-motion', appMotion.isReduced)
  })

  // Where the next page begins, when the last one is gone
  $effect(() =>
    keepFocus(() => document.querySelector<HTMLElement>('main > [tabindex="-1"]'))(document.body),
  )

  /** Also lets the voices play, if the browser has waited for this. */
  function act() {
    live.noteActivity()
    live.voice.unblock()
  }

  /** Browsers also report a pointer that stays where it is while the page changes. */
  function movePointer(event: PointerEvent) {
    if (event.movementX || event.movementY) live.noteActivity()
  }
</script>

<!-- Everything the user does in the app counts, also in line and in dialogs (STA-1). -->
<svelte:window
  onkeydowncapture={act}
  onpointerdowncapture={act}
  onpointerupcapture={() => live.voice.unblock()}
  onpointermovecapture={movePointer}
/>

{#if live.status === 'connected'}
  <Lounge ondeleted={() => (isDeleted = true)} />
{:else}
  <main class={{ long: live.status === 'first_visit' || live.status === 'device_check' }}>
    <h1>Twominal Lounge</h1>
    {#if live.status === 'signed_out'}
      <SignIn
        notice={isDeleted ? 'Your account is deleted, with everything stored about you.' : ''}
      />
    {:else if live.status === 'first_visit'}
      <FirstVisit />
    {:else if live.status === 'device_check'}
      <DeviceCheck />
    {:else if live.status === 'banned'}
      <BannedPage ondeleted={() => (isDeleted = true)} />
    {:else}
      <p role="status" tabindex="-1">
        {#if live.status === 'connecting'}
          Connecting…
        {:else if live.status === 'insecure'}
          This page is not encrypted. Open it at an address that starts with https.
        {:else if live.status === 'in_line'}
          The lounge is full.
          {live.placeInLine === 1
            ? 'You are first in line.'
            : `You are number ${live.placeInLine} in line.`}
        {:else if live.status === 'left_line'}
          You have left the line.
        {:else if live.status === 'entered_elsewhere' && live.placeInLine}
          Your place in line has moved to another device or tab, because your account is waiting
          there now.
        {:else if live.status === 'entered_elsewhere'}
          Your visit here has ended, because your account entered the lounge from another device or
          tab.
        {:else if live.status === 'removed'}
          An admin has removed you from the lounge. You can enter again.
        {:else}
          Cannot reach the lounge.
        {/if}
      </p>
    {/if}
    {#if live.status === 'in_line'}
      <p>
        You will enter automatically when it is your turn. If you close or reload this page, you lose
        your place.
      </p>
      <button onclick={() => live.leaveLine()}>Leave the line</button>
    {:else if live.status === 'left_line' || live.status === 'removed'}
      <button onclick={() => live.connect()}>Enter the lounge</button>
    {:else if live.status === 'disconnected'}
      <button onclick={() => live.connect()}>Try again</button>
    {:else if live.status === 'entered_elsewhere'}
      <button onclick={() => live.connect()}>Enter here</button>
    {/if}
  </main>
{/if}

<style>
  :global(:root) {
    /* Unless the user has chosen one of them, see theme.svelte.ts. */
    color-scheme: light dark;
    /* The window of the desktop app has a color of its own behind the page. */
    background: Canvas;
    font-family: system-ui, sans-serif;
    /* How long the colors of a new theme take, see motion.svelte.ts. */
    --theme-fade: 150ms;
    /* Keeps what has the focus out from under the buttons below. */
    scroll-padding-bottom: 5rem;
  }

  :global(:root[data-reduced-motion]) {
    --theme-fade: 0s;
  }

  /* Only what has colors of its own. Everything in it follows, and Safari would take much longer
     if that had to fade too. A view transition would keep clicks from arriving (ANI-4). */
  :global(:root),
  :global(dialog) {
    transition:
      background-color var(--theme-fade),
      color var(--theme-fade);
  }

  /* It has more than 3 to 1 on everything that has one color. Browsers have a color for this too,
     but on a light page, it is hard to see. */
  :global(:focus-visible) {
    outline: 3px solid CanvasText;
    outline-offset: 2px;
  }

  /* Inside and in two colors, for what has a picture below it, which can have any color. */
  :global(.on-picture:focus-visible) {
    outline: none;
  }

  :global(.on-picture:focus-visible)::after {
    content: '';
    position: absolute;
    inset: 0;
    border: 3px solid #fff;
    box-shadow: inset 0 0 0 3px #2e2636;
    pointer-events: none;
  }

  /* Where a page begins. The focus is only there to have screen readers read it. */
  :global([tabindex='-1']:is(h2, p):focus) {
    outline: none;
  }

  main {
    max-width: 40rem;
    margin: 20vh auto 0;
    padding: 0 1rem;
    text-align: center;
  }

  /* The choices need the room. */
  .long {
    margin-block: 2rem;
  }

  :global(.for-screen-readers) {
    position: absolute;
    clip-path: inset(50%);
    width: 1px;
    height: 1px;
    overflow: hidden;
  }

  :global(button) {
    font: inherit;
    padding: 0.5rem 1rem;
  }

  /* For a moment, while something is on its way. A button that is really disabled would lose the
     focus. */
  :global([aria-disabled='true']) {
    color: GrayText;
  }

  :global(.buttons) {
    display: flex;
    flex-wrap: wrap;
    justify-content: center;
    gap: 0.5rem;
  }

  :global(form .buttons) {
    padding-block: 1rem;
    background: Canvas;
  }

  /* Long forms can be left from anywhere, unless this would cover most of the window. */
  @media (min-height: 30rem) {
    :global(form .buttons) {
      position: sticky;
      bottom: 0;
    }
  }

  /* What avatars and pets stand on. It is light in both themes, because their
     outlines are dark. */
  :global(.floor) {
    border-radius: 0.75rem;
    background: #dfe5ec;
  }

  :global(fieldset) {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
    margin: 0 0 1rem;
    padding: 0;
    border: 0;
  }

  :global(legend) {
    margin-bottom: 0.5rem;
    padding: 0;
    font-weight: bold;
  }

  :global(fieldset label) {
    display: flex;
    align-items: center;
    gap: 0.375rem;
    padding: 0.375rem 0.625rem;
    border: 1px solid GrayText;
    border-radius: 0.75rem;
    cursor: pointer;
  }

  :global(fieldset label:has(:checked)) {
    border-color: currentColor;
    box-shadow: inset 0 0 0 1px currentColor;
  }

  :global(fieldset input) {
    margin: 0;
  }
</style>
