<script lang="ts">
  import DeleteAccount from './DeleteAccount.svelte'
  import { live } from './live.svelte'
  import { describeEnd } from './time'

  /** What someone sees who an admin has banned (MOD-4). They can still delete everything (ACC-8). */
  let { ondeleted }: { ondeleted: () => void } = $props()

  let isDeleting = $state(false)
  /** Why it did not work. */
  let problem = $state('')

  /** There is no live connection that could notice it, so this asks the service where to go. */
  async function signOut() {
    problem = await live.signOut()
    if (!problem) live.connect()
  }

  function leave() {
    ondeleted()
    live.connect()
  }
</script>

<p role="status" tabindex="-1">
  An admin has banned you from the lounge {describeEnd(live.bannedUntil)}.
</p>
<div class="buttons">
  <button onclick={() => live.connect()}>Try again</button>
  <button onclick={signOut}>Sign out</button>
  <button onclick={() => (isDeleting = true)}>Delete account</button>
</div>
<p role="alert">{problem}</p>
{#if isDeleting}
  <DeleteAccount ondeleted={leave} onclose={() => (isDeleting = false)} />
{/if}
