<script lang="ts">
  import { pets } from './appearance'
  import AvatarPicture from './AvatarPicture.svelte'
  import ChangeAppearance from './ChangeAppearance.svelte'
  import DeleteAccount from './DeleteAccount.svelte'
  import FirstVisit from './FirstVisit.svelte'
  import { live } from './live.svelte'
  import PetPicture from './PetPicture.svelte'
  import SignIn from './SignIn.svelte'

  let couldNotSignOut = $state(false)
  /** What the user is doing in a dialog. */
  let doing = $state<'change_avatar' | 'change_pet' | 'delete_account'>()
  /** Whether the last account that was signed in here has just been deleted. */
  let isDeleted = $state(false)

  live.connect()

  $effect(() => {
    if (live.status === 'connected') isDeleted = false
    // The dialog is gone too, and must not come back by itself.
    else doing = undefined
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

<main class={{ 'first-visit': live.status === 'first_visit' }}>
  <h1>Twominal Lounge</h1>
  {#if live.status === 'signed_out'}
    <SignIn notice={isDeleted ? 'Your account is deleted, with everything stored about you.' : ''} />
  {:else if live.status === 'first_visit'}
    <FirstVisit />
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
    <!-- Until there is a map to walk on. -->
    <h2>In the lounge</h2>
    <ul>
      {#each live.people as person (person.username)}
        <li>
          <div class="floor">
            <AvatarPicture look={person.look} />
            {#if person.pet}
              <PetPicture kind={person.pet} />
            {/if}
          </div>
          {person.username}
          {#if person.pet}
            <span class="for-screen-readers">with a pet: {pets[person.pet].label}</span>
          {/if}
        </li>
      {/each}
    </ul>
    <div class="buttons">
      <button onclick={() => (doing = 'change_avatar')}>Change avatar</button>
      <button onclick={() => (doing = 'change_pet')}>Change pet</button>
      <button onclick={signOut}>Sign out</button>
      <button onclick={() => (doing = 'delete_account')}>Delete account</button>
    </div>
    {#if doing === 'delete_account'}
      <DeleteAccount
        ondeleted={() => (isDeleted = true)}
        onclose={() => (doing = undefined)}
      />
    {:else if doing && live.me}
      <ChangeAppearance
        part={doing === 'change_avatar' ? 'avatar' : 'pet'}
        current={live.me}
        onclose={() => (doing = undefined)}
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
    /* Keeps what has the focus out from under the buttons below. */
    scroll-padding-bottom: 5rem;
  }

  main {
    max-width: 40rem;
    margin: 20vh auto 0;
    padding: 0 1rem;
    text-align: center;
  }

  /* The choices need the room. */
  .first-visit {
    margin-block: 2rem;
  }

  ul {
    display: flex;
    flex-wrap: wrap;
    justify-content: center;
    gap: 1rem;
    padding: 0;
    list-style: none;
  }

  li .floor {
    display: grid;
    grid-template-columns: 4rem 2.5rem;
    align-items: end;
    justify-content: center;
    width: 7rem;
    margin-bottom: 0.25rem;
    padding: 0.5rem;
  }

  li .floor > :global(:only-child) {
    grid-column: 1 / -1;
    width: 4rem;
    margin: 0 auto;
  }

  :global(.for-screen-readers) {
    position: absolute;
    clip-path: inset(50%);
    width: 1px;
    height: 1px;
    overflow: hidden;
  }

  :global(button) {
    font: inherit;
    padding: 0.5rem 1rem;
  }

  :global(.buttons) {
    display: flex;
    flex-wrap: wrap;
    justify-content: center;
    gap: 0.5rem;
  }

  /* Long forms can be left from anywhere. */
  :global(form .buttons) {
    position: sticky;
    bottom: 0;
    padding-block: 1rem;
    background: Canvas;
  }

  /* What avatars and pets stand on. It is light in both themes, because their
     outlines are dark. */
  :global(.floor) {
    border-radius: 0.75rem;
    background: #dfe5ec;
  }

  :global(fieldset) {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
    margin: 0 0 1rem;
    padding: 0;
    border: 0;
  }

  :global(legend) {
    margin-bottom: 0.5rem;
    padding: 0;
    font-weight: bold;
  }

  :global(fieldset label) {
    display: flex;
    align-items: center;
    gap: 0.375rem;
    padding: 0.375rem 0.625rem;
    border: 1px solid GrayText;
    border-radius: 0.75rem;
    cursor: pointer;
  }

  :global(fieldset label:has(:checked)) {
    border-color: currentColor;
    box-shadow: inset 0 0 0 1px currentColor;
  }

  :global(fieldset input) {
    margin: 0;
  }
</style>
