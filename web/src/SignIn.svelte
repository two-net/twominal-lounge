<script lang="ts">
  import { live } from './live.svelte'

  let isNew = $state(false)
  let username = $state('')
  let password = $state('')
  let isBusy = $state(false)
  /** Why it did not work. */
  let problem = $state('')

  async function submit(event: SubmitEvent) {
    event.preventDefault()
    if (isBusy) return
    isBusy = true
    problem = ''
    problem = await send()
    isBusy = false
    if (!problem) live.connect()
  }

  /** Returns what went wrong, if anything did. */
  async function send() {
    try {
      const response = await fetch(isNew ? '/sign-up' : '/sign-in', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ username, password }),
      })
      if (response.ok) return ''
      // The service explains what the user can do about it. Other errors can
      // come from the hosting in front of it, as a whole page.
      if (response.status < 500) return await response.text()
    } catch {
      // The service did not answer.
    }
    return 'Cannot reach the lounge. Try again in a moment.'
  }

  function change() {
    isNew = !isNew
    problem = ''
  }
</script>

<h2>{isNew ? 'Create an account' : 'Sign in'}</h2>
<form onsubmit={submit}>
  <label for="username">Username</label>
  <input
    id="username"
    name="username"
    autocomplete="username"
    autocapitalize="none"
    spellcheck="false"
    required
    aria-describedby={isNew ? 'username-hint' : undefined}
    bind:value={username}
  />
  {#if isNew}
    <p id="username-hint" class="hint">
      3 to 20 letters A to Z, digits or underscores. Others see this name.
    </p>
  {/if}

  <label for="password">Password</label>
  <input
    id="password"
    name="password"
    type="password"
    autocomplete={isNew ? 'new-password' : 'current-password'}
    required
    aria-describedby={isNew ? 'password-hint' : undefined}
    bind:value={password}
  />
  {#if isNew}
    <p id="password-hint" class="hint">At least 12 characters.</p>
  {/if}

  <p role="alert">{problem}</p>
  <button disabled={isBusy}>{isNew ? 'Create account' : 'Sign in'}</button>
</form>
<p>
  {isNew ? 'Already have an account?' : 'New here?'}
  <button type="button" onclick={change}>
    {isNew ? 'Sign in' : 'Create an account'}
  </button>
</p>

<style>
  form {
    display: grid;
    gap: 0.5rem;
    max-width: 20rem;
    margin: 0 auto 2rem;
    text-align: start;
  }

  input {
    font: inherit;
    padding: 0.5rem;
  }

  p {
    margin: 0;
  }

  .hint {
    font-size: 0.875rem;
  }

  [role='alert'] {
    font-weight: bold;
  }
</style>
