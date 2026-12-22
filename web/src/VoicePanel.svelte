<script lang="ts">
  import { live } from './live.svelte'

  /** The microphone, the camera, and who can hear and see the user. */

  const names = new Intl.ListFormat('en')

  const { voice } = live

  /** This always shows, so that nobody can listen in unseen (VOC-2). */
  let connected = $derived.by(() => {
    const usernames = voice.connections.map(({ username }) => username)
    // In the order of the people list, which does not change with every step
    usernames.sort(new Intl.Collator('en').compare)
    return usernames.length ? `Connected to ${names.format(usernames)}` : 'Connected to nobody'
  })
</script>

<div class="voice">
  <p role="status">{connected}</p>
  <button disabled={voice.isAsking} onclick={() => voice.toggleMicrophone()}>
    <svg viewBox="0 0 16 16" aria-hidden="true">
      <rect x="5.5" y="1" width="5" height="8.5" rx="2.5" />
      <path d="M3 7.5a5 5 0 0 0 10 0M8 12.5V15" />
      {#if voice.isMuted}<path class="gap" d="M2 2l12 12" /><path d="M2 2l12 12" />{/if}
    </svg>
    {voice.isMuted ? 'Unmute' : 'Mute'} microphone
  </button>
  <button disabled={voice.isAskingForCamera} onclick={() => voice.toggleCamera()}>
    <svg viewBox="0 0 16 16" aria-hidden="true">
      <rect x="1.5" y="4" width="8.5" height="8" rx="1.5" />
      <path class="lens" d="M11.5 7.5L14.5 5.25V10.75L11.5 8.5Z" />
      {#if !voice.camera}<path class="gap" d="M2 2l12 12" /><path d="M2 2l12 12" />{/if}
    </svg>
    Turn {voice.camera ? 'off' : 'on'} camera
  </button>
  <p role="status">
    {#if voice.isInterrupted}Voice and video are interrupted. Connecting again…{/if}
    {#if voice.isBlocked}Click anywhere or press a key to hear others.{/if}
    {voice.notice}
    {voice.cameraNotice}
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
