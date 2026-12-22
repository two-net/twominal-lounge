<script lang="ts">
  import DeleteAccount from './DeleteAccount.svelte'
  import { live } from './live.svelte'
  import SignIn from './SignIn.svelte'

  let couldNotSignOut = $state(false)
  let isDeleting = $state(false)
  /** Whether the last account that was signed in here has just been deleted. */
  let isDeleted = $state(false)

  live.connect()

  $effect(() => {
    if (live.status === 'connected') isDeleted = false
    // The dialog is gone too, and must not come back by itself.
    else isDeleting = false
  })

  /** The live connection notices when it worked. */
  async function signOut() {
    couldNotSignOut = false
    try {
      const response = await fetch('/sign-out', { method: 'POST' })
      couldNotSignOut = !response.ok
    } catch {
      couldNotSignOut = true
    }
  }
</script>

<main>
  <h1>Twominal Lounge</h1>
  {#if live.status === 'signed_out'}
    <SignIn notice={isDeleted ? 'Your account is deleted, with everything stored about you.' : ''} />
  {:else}
    <p role="status">
      {#if live.status === 'connecting'}
        Connecting…
      {:else if live.status === 'connected'}
        Signed in as {live.username}
      {:else if live.status === 'insecure'}
        This page is not encrypted. Open it at an address that starts with https.
      {:else if live.status === 'entered_elsewhere'}
        Your visit here has ended, because your account entered the lounge from another device or
        tab.
      {:else}
        Cannot reach the lounge.
      {/if}
    </p>
  {/if}
  {#if live.status === 'connected'}
    <button onclick={signOut}>Sign out</button>
    <button onclick={() => (isDeleting = true)}>Delete account</button>
    {#if isDeleting}
      <DeleteAccount
        ondeleted={() => (isDeleted = true)}
        onclose={() => (isDeleting = false)}
      />
    {/if}
    <p role="alert">
      {#if couldNotSignOut}
        You are still signed in, because the lounge did not answer. Try again.
      {/if}
    </p>
  {:else if live.status === 'disconnected'}
    <button onclick={() => live.connect()}>Try again</button>
  {:else if live.status === 'entered_elsewhere'}
    <button onclick={() => live.connect()}>Enter here</button>
  {/if}
</main>

<style>
  :global(:root) {
    color-scheme: light dark;
    font-family: system-ui, sans-serif;
  }

  main {
    max-width: 40rem;
    margin: 20vh auto 0;
    padding: 0 1rem;
    text-align: center;
  }

  :global(button) {
    font: inherit;
    padding: 0.5rem 1rem;
  }
</style>
