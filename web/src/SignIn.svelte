<script lang="ts">
  import { live } from './live.svelte'
  import RecoveryCode from './RecoveryCode.svelte'

  type Mode = 'sign_in' | 'sign_up' | 'recover'

  const modes = {
    sign_in: { address: '/sign-in', title: 'Sign in', button: 'Sign in' },
    sign_up: { address: '/sign-up', title: 'Create an account', button: 'Create account' },
    recover: { address: '/recover', title: 'Set a new password', button: 'Set password' },
  }

  let mode = $state<Mode>('sign_in')
  let username = $state('')
  let recoveryCode = $state('')
  let password = $state('')
  let isBusy = $state(false)
  /** Why it did not work. */
  let problem = $state('')
  /** A code that the user has to save before going on. */
  let newCode = $state('')

  async function submit(event: SubmitEvent) {
    event.preventDefault()
    if (isBusy) return
    isBusy = true
    problem = ''
    problem = await send()
    isBusy = false
    if (!problem && !newCode) live.connect()
  }

  /** Returns what went wrong, if anything did. */
  async function send() {
    try {
      const response = await fetch(modes[mode].address, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({
          username,
          password,
          recovery_code: mode === 'recover' ? recoveryCode : undefined,
        }),
      })
      // The service sends a body only when there is a new code.
      if (response.status === 200) {
        const body = (await response.json()) as { recovery_code: string }
        newCode = body.recovery_code
      }
      if (response.ok) return ''
      // The service explains what the user can do about it. Other errors can
      // come from the hosting in front of it, as a whole page.
      if (response.status < 500) return await response.text()
    } catch {
      // The service did not answer.
    }
    return 'Cannot reach the lounge. Try again in a moment.'
  }

  function change(to: Mode) {
    mode = to
    // What was typed as the old password is not meant to be the new one.
    password = ''
    problem = ''
  }
</script>

{#if newCode}
  <RecoveryCode code={newCode} onsaved={() => live.connect()} />
{:else}
  <h2>{modes[mode].title}</h2>
  <form onsubmit={submit}>
    <label for="username">Username</label>
    <input
      id="username"
      name="username"
      autocomplete="username"
      autocapitalize="none"
      spellcheck="false"
      required
      aria-describedby={mode === 'sign_up' ? 'username-hint' : undefined}
      bind:value={username}
    />
    {#if mode === 'sign_up'}
      <p id="username-hint" class="hint">
        3 to 20 letters A to Z, digits or underscores. Others see this name.
      </p>
    {/if}

    {#if mode === 'recover'}
      <label for="recovery-code">Recovery code</label>
      <input
        id="recovery-code"
        name="recovery-code"
        autocomplete="off"
        autocapitalize="characters"
        spellcheck="false"
        required
        aria-describedby="recovery-code-hint"
        bind:value={recoveryCode}
      />
      <p id="recovery-code-hint" class="hint">
        The 20 letters and digits you saved. You get a new code after this, and every device is
        signed out.
      </p>
    {/if}

    <label for="password">{mode === 'recover' ? 'New password' : 'Password'}</label>
    <!-- A new field for each kind of password, so that browsers do not fill in the old one. -->
    {#key mode}
      <input
        id="password"
        name="password"
        type="password"
        autocomplete={mode === 'sign_in' ? 'current-password' : 'new-password'}
        required
        aria-describedby={mode === 'sign_in' ? undefined : 'password-hint'}
        bind:value={password}
      />
    {/key}
    {#if mode !== 'sign_in'}
      <p id="password-hint" class="hint">At least 12 characters.</p>
    {/if}

    <p role="alert">{problem}</p>
    <button disabled={isBusy}>{modes[mode].button}</button>
  </form>
  {#if mode === 'sign_in'}
    <p>
      Forgot your password?
      <button type="button" onclick={() => change('recover')}>Use your recovery code</button>
    </p>
    <p>
      New here?
      <button type="button" onclick={() => change('sign_up')}>Create an account</button>
    </p>
  {:else}
    <p>
      {mode === 'sign_up' ? 'Already have an account?' : 'Remember your password?'}
      <button type="button" onclick={() => change('sign_in')}>Sign in</button>
    </p>
  {/if}
{/if}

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

  form ~ p {
    margin-top: 0.5rem;
  }

  .hint {
    font-size: 0.875rem;
  }

  [role='alert'] {
    font-weight: bold;
  }
</style>
