<script lang="ts">
  import { post } from './post'
  import { appTheme, type Theme } from './theme.svelte'

  /** Lets the user choose the theme (THM-1). */

  const themes: { theme: Theme; label: string }[] = [
    { theme: 'system', label: 'System' },
    { theme: 'dark', label: 'Dark' },
    { theme: 'light', label: 'Light' },
  ]

  const id = $props.id()

  /** What the account has. */
  let saved = appTheme.current
  let isSaving = false
  /** Why a change was not saved. */
  let problem = $state('')

  /** Applies at once, and goes back if the service does not save it. */
  async function change(theme: Theme) {
    problem = ''
    appTheme.use(theme)
    // One at a time, or an older one could be the last to arrive.
    if (isSaving) return
    isSaving = true
    while (appTheme.current !== saved) {
      const latest = appTheme.current
      const result = await post('/theme', { theme: latest })
      if (result.problem) {
        problem = result.problem
        appTheme.use(saved)
      } else {
        saved = latest
      }
    }
    isSaving = false
  }
</script>

<div class="theme">
  <fieldset aria-describedby="{id}-hint">
    <legend>Theme</legend>
    {#each themes as { theme, label } (theme)}
      <label>
        <input
          type="radio"
          name="theme"
          value={theme}
          checked={appTheme.current === theme}
          onchange={() => change(theme)}
        />
        {label}
      </label>
    {/each}
  </fieldset>
  <p id="{id}-hint" class="hint">System is dark or light whenever your device is.</p>
  <p role="status">{problem}</p>
</div>

<style>
  /* Like the tests of the devices below */
  .theme {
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
