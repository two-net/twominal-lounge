<script lang="ts">
  import { live } from './live.svelte'
  import SignIn from './SignIn.svelte'

  let couldNotSignOut = $state(false)

  live.connect()

  /** The live connection notices when it worked, here and in other tabs. */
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
    <SignIn />
  {:else}
    <p role="status">
      {#if live.status === 'connecting'}
        Connecting…
      {:else if live.status === 'connected'}
        Signed in as {live.username}
      {:else if live.status === 'insecure'}
        This page is not encrypted. Open it at an address that starts with https.
      {:else}
        Cannot reach the lounge.
      {/if}
    </p>
  {/if}
  {#if live.status === 'connected'}
    <button onclick={signOut}>Sign out</button>
    <p role="alert">
      {#if couldNotSignOut}
        You are still signed in, because the lounge did not answer. Try again.
      {/if}
    </p>
  {:else if live.status === 'disconnected'}
    <button onclick={() => live.connect()}>Try again</button>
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
