<script lang="ts">
  import { elsewhere, isDesktop } from './elsewhere.svelte'
  import KeyElsewhere from './KeyElsewhere.svelte'
  import { isFree, keyLabel, keyName } from './keys'
  import { live } from './live.svelte'
  import { post } from './post'
  import type { PushToTalk } from './voice.svelte'

  /** Turns push to talk on or off, and changes its key (PTT-1, PTT-4). */

  const { voice } = live

  const id = $props.id()

  /** What the account has. */
  let saved = voice.pushToTalk
  let isSaving = false
  /** Whether the next key that the user presses is the new one. */
  let isChoosing = $state(false)
  $effect(() => {
    if (isChoosing) return elsewhere.pause()
  })
  /** What has become of a change. */
  let news = $state('')

  /** Applies at once, and goes back if the service does not save it. */
  async function change(part: Partial<PushToTalk>) {
    voice.setPushToTalk({ ...voice.pushToTalk, ...part })
    // One at a time, or an older one could be the last to arrive.
    if (isSaving) return
    isSaving = true
    while (voice.pushToTalk !== saved) {
      const latest = voice.pushToTalk
      const { problem } = await post('/push-to-talk', latest)
      if (problem) {
        news = problem
        voice.setPushToTalk(saved)
      } else {
        saved = latest
      }
    }
    isSaving = false
  }

  function startChoosing(event: MouseEvent & { currentTarget: HTMLElement }) {
    news = ''
    isChoosing = !isChoosing
    // Safari does not do this on a click, and the key has to arrive here.
    event.currentTarget.focus()
  }

  function choose(event: KeyboardEvent) {
    if (!isChoosing) return
    // Nothing else may use the key now, or the old one would open the microphone.
    event.stopPropagation()
    // The way out for those who do not use a mouse
    if (event.code === 'Tab') return
    const isCombination = event.ctrlKey || event.metaKey || event.altKey
    if (!isCombination) event.preventDefault()
    if (event.repeat) return
    if (event.code === 'Escape') {
      isChoosing = false
    } else if (isCombination || !isFree(event.code)) {
      news = 'This key is used for something else. Press another one.'
    } else {
      isChoosing = false
      const key = keyName(event.code)
      news = `The key is now ${keyLabel(key)}.`
      change({ key })
    }
  }
</script>

<div class="push-to-talk">
  <label>
    <input
      type="checkbox"
      aria-describedby="{id}-hint"
      bind:checked={
        () => voice.pushToTalk.is_on,
        (is_on) => {
          news = ''
          change({ is_on })
        }
      }
    />
    Push to talk
  </label>
  <p id="{id}-hint" class="hint">
    When this is on, others hear you only while you hold {keyLabel(voice.pushToTalk.key)}.
  </p>
  <button
    type="button"
    onclick={startChoosing}
    onkeydown={choose}
    onblur={() => (isChoosing = false)}
  >
    {isChoosing ? 'Press the new key, or Escape to cancel' : 'Change the key'}
  </button>
  <p role="status">{news}</p>
  {#if isDesktop}<KeyElsewhere />{/if}
</div>

<style>
  /* Like the tests of the devices above */
  .push-to-talk {
    display: grid;
    gap: 0.5rem;
    max-width: 26rem;
    margin: 1.5rem auto;
    text-align: start;
  }

  label {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    justify-self: start;
    font-weight: bold;
  }

  input {
    margin: 0;
  }

  button {
    justify-self: start;
  }

  p {
    margin: 0;
  }

  .hint {
    font-size: 0.875rem;
  }

  [role='status'] {
    font-weight: bold;
  }

  /* Still there for screen readers, which only notice a change to what they know. */
  [role='status']:empty {
    margin-top: -0.5rem;
  }
</style>
