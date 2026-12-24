<script lang="ts">
  import { elsewhere } from './elsewhere.svelte'
  import { keepFocus } from './focus'
  import { keysLabel } from './keys'

  /** Chooses the key for push to talk that works while another app is in front (PTT-7). */

  const id = $props.id()

  const { userAgent } = navigator
  const isMac = userAgent.includes('Mac OS X')
  const isWindows = userAgent.includes('Windows')

  /** Whether the next keys that the user holds together are the new ones. */
  let isChoosing = $state(false)
  $effect(() => {
    if (isChoosing) return elsewhere.pause()
  })
  let chooseButton: HTMLElement
  /** Those that they have pressed so far. */
  let pressed: string[] = []
  /** What has become of a change. */
  let news = $state('')

  let label = $derived(elsewhere.codes.length ? keysLabel(elsewhere.codes) : 'None')

  function startChoosing(event: MouseEvent & { currentTarget: HTMLElement }) {
    news = ''
    pressed = []
    isChoosing = !isChoosing
    // Safari does not do this on a click, and the keys have to arrive here.
    event.currentTarget.focus()
  }

  function press(event: KeyboardEvent) {
    if (!isChoosing) return
    // Nothing else may use the keys now.
    event.stopPropagation()
    // The way out for those who do not use a mouse
    if (event.code === 'Tab' && !event.ctrlKey && !event.metaKey && !event.altKey) return
    event.preventDefault()
    if (event.repeat) return
    if (event.code === 'Escape' && !pressed.length) isChoosing = false
    else if (!pressed.includes(event.code)) pressed.push(event.code)
  }

  /** The first one that goes up ends it. On a Mac, some others are never reported as up. */
  function release(event: KeyboardEvent) {
    if (!isChoosing || !pressed.length) return
    event.stopPropagation()
    event.preventDefault()
    isChoosing = false
    change(pressed)
  }

  async function change(codes: string[]) {
    if (!(await elsewhere.choose(codes))) {
      news = 'This key cannot be used here. Choose another one.'
    } else {
      news = codes.length ? `The key for other apps is now ${label}.` : 'The key is removed.'
    }
  }
</script>

<div
  class="elsewhere"
  role="group"
  aria-labelledby="{id}-name"
  aria-describedby="{id}-hint"
  {@attach keepFocus(() => chooseButton)}
>
  <p id="{id}-name" class="name">Key while another app is in front: {label}</p>
  <p id="{id}-hint" class="hint">
    Hold it to talk while you use a game or another app, which gets the key too. It only works
    while push to talk is on. Your system then shows that the microphone is in use, but others
    hear you only while you hold the key.
    {#if isMac}
      macOS asks you to allow this under Input Monitoring. Twominal Lounge only checks the key that
      you choose.
    {:else if isWindows}
      It does not work in apps that run as administrator.
    {/if}
  </p>
  <div class="choices">
    <button
      type="button"
      onclick={startChoosing}
      onkeydown={press}
      onkeyup={release}
      onblur={() => (isChoosing = false)}
      {@attach (element) => {
        chooseButton = element
      }}
    >
      {isChoosing ? 'Hold the new key or keys, then let go' : 'Choose a key for other apps'}
    </button>
    {#if elsewhere.codes.length && !isChoosing}
      <button type="button" onclick={() => change([])}>Remove the key</button>
    {/if}
  </div>
  <p role="status">
    {#if isChoosing}
      <span class="for-screen-readers">Hold the new key or keys, then let go.</span>
    {/if}
    {news}
    {#if elsewhere.codes.length && !elsewhere.isAllowed}
      macOS does not let Twominal Lounge notice this key yet. To allow it, open System Settings,
      choose Privacy & Security and then Input Monitoring, turn on Twominal Lounge, and restart it.
      Everything else works without it.
    {/if}
  </p>
</div>

<style>
  .elsewhere {
    display: grid;
    gap: 0.5rem;
    margin-top: 0.5rem;
  }

  .choices {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
  }

  p {
    margin: 0;
  }

  .name,
  [role='status'] {
    font-weight: bold;
  }

  .hint {
    font-size: 0.875rem;
  }
</style>
