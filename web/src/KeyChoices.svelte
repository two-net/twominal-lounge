<script lang="ts">
  import { elsewhere } from './elsewhere.svelte'
  import { canHaveJob, keyLabel, keyName } from './keys'
  import { actions, appKeys, jobs, type Action, type Keys } from './keys.svelte'
  import { live } from './live.svelte'
  import { post } from './post'
  import { Saver } from './saver.svelte'

  /** Changes the key for each action (SET-4). */

  const id = $props.id()

  const saver = new Saver<Keys>({
    current: () => appKeys.current,
    use,
    send: (keys) => post('/keys', keys),
  })
  /** The action that gets the next key that the user presses. */
  let choosing = $state<Action>()
  $effect(() => {
    if (choosing) return elsewhere.pause()
  })
  /** What has become of a change, and where it shows. */
  let news = $state<{ of: Action | 'all'; text: string }>()

  function use(keys: Keys) {
    appKeys.use(keys)
    // Nothing would tell any more when the old key goes up.
    live.voice.release('key', true)
  }

  function startChoosing(event: MouseEvent & { currentTarget: HTMLElement }, action: Action) {
    news = undefined
    choosing = choosing === action ? undefined : action
    // Safari does not do this on a click, and the key has to arrive here.
    event.currentTarget.focus()
  }

  function choose(event: KeyboardEvent, action: Action) {
    if (choosing !== action) return
    // Nothing else may use the key now, or it would also do what it did before.
    event.stopPropagation()
    // The way out for those who do not use a mouse
    if (event.code === 'Tab') return
    const isCombination = event.ctrlKey || event.metaKey || event.altKey
    if (!isCombination) event.preventDefault()
    if (event.repeat) return
    if (event.code === 'Escape') {
      choosing = undefined
      return
    }

    const name = keyName(event.code)
    const taken = appKeys.actionOf(name)
    if (isCombination || !canHaveJob(event.code)) {
      const text = 'Your browser, your system or this app needs this key. Press another one.'
      news = { of: action, text }
    } else if (appKeys.current[action] === name) {
      news = undefined
      choosing = undefined
    } else if (taken) {
      const text = `${keyLabel(name)} already has a job: ${jobs[taken]}. Press another one.`
      news = { of: action, text }
    } else {
      choosing = undefined
      news = { of: action, text: `The key is now ${keyLabel(name)}.` }
      use({ ...appKeys.current, [action]: name })
      saver.save()
    }
  }

  function reset() {
    news = { of: 'all', text: 'All keys are back to the default ones.' }
    appKeys.reset()
    use(appKeys.current)
    saver.save()
  }
</script>

<!-- Beside what it is about, because the list is long. It is always there for screen readers,
  which only notice a change to what they know. -->
{#snippet status(of: Action | 'all')}
  <p role="status">
    {#if news?.of === of}
      {saver.problem || news.text}
    {:else if choosing === of}
      <span class="for-screen-readers">Press the new key, or Escape to cancel.</span>
    {/if}
  </p>
{/snippet}

<div class="keys" role="group" aria-labelledby="{id}-name" aria-describedby="{id}-hint">
  <p id="{id}-name" class="name">Keys</p>
  <p id="{id}-hint" class="hint">
    Choose a key to change it, and press the new one, or Escape to cancel. One key cannot have two
    jobs. The arrow keys always walk too.
  </p>
  <!-- Safari only calls it a list with this role, because it has no bullets. -->
  <ul role="list">
    {#each actions as action (action)}
      <li>
        <span id="{id}-{action}">{jobs[action]}</span>
        <button
          id="{id}-{action}-key"
          type="button"
          aria-labelledby="{id}-{action} {id}-{action}-key"
          onclick={(event) => startChoosing(event, action)}
          onkeydown={(event) => choose(event, action)}
          onblur={() => {
            if (choosing === action) choosing = undefined
          }}
        >
          {choosing === action ? 'Press a key' : appKeys.label(action)}
        </button>
        {@render status(action)}
      </li>
    {/each}
  </ul>
  <button type="button" class="reset" onclick={reset}>Use the default keys</button>
  {@render status('all')}
</div>

<style>
  /* Like the tests of the devices above */
  .keys {
    display: grid;
    gap: 0.5rem;
    max-width: 26rem;
    margin: 1.5rem auto;
    text-align: start;
  }

  ul {
    display: grid;
    gap: 0.375rem;
    margin: 0;
    padding: 0;
    list-style: none;
  }

  li {
    display: grid;
    /* The same width for every key, so that nothing moves while the user chooses one. */
    grid-template-columns: 1fr 9rem;
    align-items: center;
    column-gap: 0.75rem;
  }

  li button {
    padding-block: 0.25rem;
  }

  li p {
    grid-column: 1 / -1;
  }

  .reset {
    justify-self: start;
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
