<script lang="ts" generics="Value extends string">
  import { post } from './post'

  /** Lets the user choose one of a few values for a setting that the account keeps (SET-1). */
  let { legend, hint, options, name, address, current, use }: {
    legend: string
    hint: string
    options: { value: Value; label: string }[]
    /** What the service calls the setting. */
    name: string
    /** Where the service takes a change. */
    address: string
    /** What the app has now. */
    current: Value
    /** Changes what the app has now. */
    use: (value: Value) => void
  } = $props()

  const id = $props.id()

  /** What the account has. */
  // svelte-ignore state_referenced_locally
  let saved = current
  let isSaving = false
  /** Why a change was not saved. */
  let problem = $state('')

  /** Applies at once, and goes back if the service does not save it. */
  async function change(value: Value) {
    problem = ''
    use(value)
    // One at a time, or an older one could be the last to arrive.
    if (isSaving) return
    isSaving = true
    while (current !== saved) {
      const latest = current
      const result = await post(address, { [name]: latest })
      if (result.problem) {
        problem = result.problem
        use(saved)
      } else {
        saved = latest
      }
    }
    isSaving = false
  }

  /** While an arrow key is held down, the whole page would flash in one theme after another (ANI-6). */
  function press(event: KeyboardEvent) {
    if (event.repeat && event.key.startsWith('Arrow')) event.preventDefault()
  }
</script>

<div class="choice">
  <fieldset aria-describedby="{id}-hint">
    <legend>{legend}</legend>
    {#each options as { value, label } (value)}
      <label>
        <input
          type="radio"
          {name}
          {value}
          checked={current === value}
          onchange={() => change(value)}
          onkeydown={press}
        />
        {label}
      </label>
    {/each}
  </fieldset>
  <p id="{id}-hint" class="hint">{hint}</p>
  <p role="status">{problem}</p>
</div>

<style>
  /* Like the tests of the devices below */
  .choice {
    display: grid;
    gap: 0.5rem;
    max-width: 26rem;
    margin: 1.5rem auto;
    text-align: start;
  }

  fieldset {
    margin: 0;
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
