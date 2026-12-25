<script lang="ts">
  import { untrack } from 'svelte'
  import { elsewhere, isDesktop } from './elsewhere.svelte'
  import { isTextField, keyName } from './keys'
  import { appKeys } from './keys.svelte'
  import { live } from './live.svelte'
  import { describeEnd } from './time'

  /** The microphone, the camera, sharing, and who can hear and see the user. */

  const names = new Intl.ListFormat('en')

  const { voice } = live

  /** This always shows, so that nobody can listen in unseen (VOC-2). */
  let connected = $derived.by(() => {
    const usernames = voice.connections.map(({ username }) => username)
    // In the order of the people list, which does not change with every step
    usernames.sort(new Intl.Collator('en').compare)
    return usernames.length ? `Connected to ${names.format(usernames)}` : 'Connected to nobody'
  })

  let muteKey = $derived(appKeys.current.mute_key)

  /** Whether the user has muted or unmuted with the key, which can be far from the button. */
  let hasUsedKey = $state(false)

  /**
   * Both keys work wherever the focus is, except where the user types (SET-3). Only one of them
   * has a job at a time, because push to talk replaces the button and what it does (PTT-3).
   */
  function press(event: KeyboardEvent) {
    // These belong to the browser. On a Mac, the key would never be reported as up.
    if (event.ctrlKey || event.metaKey || event.altKey) return voice.release('key')
    if (isTextField(event.target)) return
    if (!voice.isPushToTalk) {
      if (keyName(event.code) !== muteKey) return
      event.preventDefault()
      if (event.repeat) return
      hasUsedKey = true
      return voice.toggleMicrophone()
    }
    if (keyName(event.code) !== appKeys.current.push_to_talk_key) return
    event.preventDefault()
    // The key may be down for another reason, for example because it was just chosen.
    if (!event.repeat) voice.hold('key')
  }

  function release(event: KeyboardEvent) {
    if (keyName(event.code) === appKeys.current.push_to_talk_key) voice.release('key')
  }

  /** From here on, the keys would type. */
  function moveFocus(event: FocusEvent) {
    if (!isTextField(event.target)) return
    voice.release('key')
    voice.release('key_elsewhere')
  }

  /** The key for other apps also works in this one, with the same exception (PTT-7). */
  function changeElsewhere(isHeld: boolean) {
    // The desktop app has waited for the last word already.
    if (!isHeld) return voice.release('key_elsewhere', true)
    // On a Mac, the page still has the focus while the app is hidden.
    const isInFront = document.hasFocus() && !document.hidden
    const isTyping = isInFront && isTextField(document.activeElement)
    if (!isTyping && !elsewhere.isChoosing) voice.hold('key_elsewhere')
  }

  $effect(() => {
    if (isDesktop && voice.isPushToTalk) return elsewhere.watch(changeElsewhere)
  })

  $effect(() => {
    if (elsewhere.isWatched && !voice.mutedUntil) untrack(() => voice.prepare())
  })

  /** The app does not always lose the focus when it is hidden, but the key is gone (PTT-6). */
  function changeVisibility() {
    if (document.hidden) voice.release('key', true)
  }
</script>

<svelte:window
  onkeydown={press}
  onkeyup={release}
  onfocusin={moveFocus}
  onblur={() => voice.release('key', true)}
  onfocus={() => elsewhere.retry()}
/>
<svelte:document onvisibilitychange={changeVisibility} />

<div class="voice">
  <p role="status">{connected}</p>
  <!-- With push to talk, the key replaces it, and it only shows whether sound is sent (PTT-9). -->
  <button
    class={{ indicator: voice.isPushToTalk }}
    disabled={voice.isPushToTalk}
    aria-disabled={voice.isAsking || !!voice.mutedUntil}
    aria-keyshortcuts={voice.isPushToTalk || muteKey.length > 1 ? undefined : muteKey}
    onclick={() => voice.toggleMicrophone()}
  >
    <svg viewBox="0 0 16 16" aria-hidden="true">
      <rect x="5.5" y="1" width="5" height="8.5" rx="2.5" />
      <path d="M3 7.5a5 5 0 0 0 10 0M8 12.5V15" />
      {#if voice.isMuted}<path class="gap" d="M2 2l12 12" /><path d="M2 2l12 12" />{/if}
    </svg>
    {#if voice.mutedUntil}
      Muted by an admin
    {:else if voice.isPushToTalk}
      <span class="either">
        <span class={{ hidden: !voice.isMuted }}>
          Hold {appKeys.label('push_to_talk_key')} to talk
        </span>
        <span class={{ hidden: voice.isMuted }}>Microphone on</span>
      </span>
    {:else}
      {voice.isMuted ? 'Unmute' : 'Mute'} microphone
    {/if}
  </button>
  <button aria-disabled={voice.isAskingForCamera} onclick={() => voice.toggleCamera()}>
    <svg viewBox="0 0 16 16" aria-hidden="true">
      <rect x="1.5" y="4" width="8.5" height="8" rx="1.5" />
      <path class="lens" d="M11.5 7.5L14.5 5.25V10.75L11.5 8.5Z" />
      {#if !voice.camera}<path class="gap" d="M2 2l12 12" /><path d="M2 2l12 12" />{/if}
    </svg>
    Turn {voice.camera ? 'off' : 'on'} camera
  </button>
  <button
    aria-disabled={voice.isAskingForShare}
    onclick={() => (voice.share ? voice.stopShare() : voice.startShare())}
  >
    <svg viewBox="0 0 16 16" aria-hidden="true">
      <path class="lens" d="M1.5 3H14.5V11H1.5Z" />
      <path d="M5 14H11" />
    </svg>
    {voice.share ? 'Stop sharing' : 'Share screen or window'}
  </button>
  <p role="status">
    {#if voice.isInterrupted}Voice and video are interrupted. Connecting again…{/if}
    {#if voice.mutedUntil}
      An admin has muted you for everyone {describeEnd(voice.mutedUntil)}.
    {/if}
    {#if voice.isBlocked}Click anywhere or press a key to hear others.{/if}
    {voice.notice}
    {voice.cameraNotice}
    {voice.shareNotice}
  </p>
  <p class="for-screen-readers" role="status">
    {#if hasUsedKey && !voice.isAsking && !voice.isPushToTalk}
      Your microphone is {voice.isMuted ? 'muted' : 'on'}.
    {/if}
  </p>
</div>

<style>
  .voice {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: center;
    gap: 0.5rem;
  }

  p {
    margin: 0;
    font-weight: bold;
    overflow-wrap: anywhere;
  }

  button {
    display: inline-flex;
    align-items: center;
    gap: 0.375rem;
  }

  /* It is there to be read. */
  .indicator {
    color: ButtonText;
  }

  /* As wide as the longer one, so that nothing moves with every word. */
  .either {
    display: grid;
  }

  .either > * {
    grid-area: 1 / 1;
  }

  .hidden {
    visibility: hidden;
  }

  svg {
    width: 1.125em;
    height: 1.125em;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.5;
    stroke-linecap: round;
  }

  rect,
  .lens {
    fill: currentColor;
  }

  .lens {
    stroke-linejoin: round;
  }

  /* Sets the line apart from the microphone or the camera behind it. */
  .gap {
    stroke: ButtonFace;
    stroke-width: 4.5;
  }
</style>
