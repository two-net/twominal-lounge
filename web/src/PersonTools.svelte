<script lang="ts">
  import { untrack } from 'svelte'
  import { banLengths, lengths, type Length, type PersonRecord } from './admin'
  import { pets } from './appearance'
  import { live } from './live.svelte'
  import { post } from './post'
  import { describeEnd } from './time'

  /** Finds someone, also if they are offline, and does something about them (MOD-4). */
  let { username }: { username: string } = $props()

  const id = $props.id()

  const places = { in_lounge: 'In the lounge', in_line: 'In line for the lounge' }

  let name = $state(untrack(() => username))
  let person = $state.raw<PersonRecord>()
  /** The places of the chosen lengths in their lists. */
  let muteLength = $state(1)
  let banLength = $state(2)
  /** What the admin may be about to do. Both end the visit of the person at once. */
  let opened = $state<'remove' | 'ban'>()
  let isBusy = $state(false)
  /** What has become of the last thing that the admin did, and whether it did not work. */
  let news = $state({ text: '', isProblem: false })

  if (untrack(() => name)) find()

  /** Loads what the service knows about someone. Returns why it did not work. */
  async function look(username: string): Promise<string> {
    const { problem, answer } = await post('/admin/person', { username })
    person = problem ? undefined : (answer as PersonRecord)
    if (problem) news = { text: problem, isProblem: true }
    return problem
  }

  async function find() {
    if (isBusy) return
    isBusy = true
    opened = undefined
    news = { text: '', isProblem: false }
    const problem = await look(name.trim())
    isBusy = false
    if (!problem) news = { text: `Found ${person!.username}.`, isProblem: false }
  }

  /** Does something about the person, and then shows how they are now. */
  async function act(address: string, done: string, body: object = {}) {
    if (isBusy) return
    isBusy = true
    news = { text: '', isProblem: false }
    const { username } = person!
    const { problem } = await post(address, { username, ...body })
    if (!problem) opened = undefined
    // Also if it did not work, because someone else can have been faster.
    const lost = await look(username)
    isBusy = false
    if (!lost) news = { text: problem || done, isProblem: !!problem }
  }

  /** How a length goes on after “for”, or how one without an end does. */
  const describe = ({ label, length }: { label: string; length: Length }) =>
    length === 'for_good' ? 'for good' : `for ${label}`

  function mute() {
    const chosen = lengths[muteLength]!
    const done = `You have muted ${person!.username} for everyone ${describe(chosen)}.`
    act('/admin/mute', done, { length: chosen.length })
  }

  function ban() {
    const chosen = banLengths[banLength]!
    const done = `You have banned ${person!.username} ${describe(chosen)}.`
    act('/admin/ban', done, { length: chosen.length })
  }

  function clearPetName() {
    const { username, pet } = person!
    act('/admin/clear-pet-name', `The pet of ${username} has no name any more.`, { kind: pet!.kind })
  }

  function end(address: string, what: string) {
    act(address, `${person!.username} is not ${what} any more.`, { length: 'over' })
  }

  function remove() {
    act('/admin/remove', `You have removed ${person!.username} from the lounge.`)
  }
</script>

<div class="person">
  <form
    onsubmit={(event) => {
      event.preventDefault()
      find()
    }}
  >
    <label for="{id}-name">Username</label>
    <div class="tools">
      <input
        id="{id}-name"
        required
        autocomplete="off"
        autocapitalize="none"
        spellcheck="false"
        bind:value={name}
      />
      <button aria-disabled={isBusy}>Find</button>
    </div>
  </form>
  <p role="status">{news.isProblem ? '' : news.text}</p>
  <p role="alert">{news.isProblem ? news.text : ''}</p>

  {#if person}
    <!-- The focus comes here when the button that had it goes away. -->
    <h3 tabindex="-1">{person.username}</h3>
    <ul role="list">
      <li>{person.whereabouts ? places[person.whereabouts] : 'Offline'}</li>
      {#if person.is_admin}<li>Admin</li>{/if}
      {#if person.muted_until}<li>Muted for everyone {describeEnd(person.muted_until)}</li>{/if}
      {#if person.ban}<li>Banned {describeEnd(person.ban.until)}</li>{/if}
      {#if person.pet}
        <li>
          {pets[person.pet.kind].label}
          {#if person.pet.name}with the name <bdi>{person.pet.name}</bdi>{:else}without a name{/if}
        </li>
      {/if}
    </ul>

    {#if person.pet?.name}
      <div class="tools">
        <button aria-disabled={isBusy} onclick={clearPetName}>
          Clear the name of the pet
        </button>
      </div>
    {/if}

    {#if person.username !== live.username && (person.muted_until || person.ban)}
      <div class="tools">
        {#if person.muted_until}
          <button aria-disabled={isBusy} onclick={() => end('/admin/mute', 'muted')}>
            End the mute
          </button>
        {/if}
        {#if person.ban}
          <button aria-disabled={isBusy} onclick={() => end('/admin/ban', 'banned')}>
            End the ban
          </button>
        {/if}
      </div>
    {/if}

    {#if person.is_admin}
      <p class="hint">
        Admins cannot be muted, removed or banned. Whoever runs the lounge can take them off the list
        of admins.
      </p>
    {:else}
      <div class="tools">
        <label for="{id}-mute">Mute for</label>
        <select id="{id}-mute" bind:value={muteLength}>
          {#each lengths as { label }, index (label)}<option value={index}>{label}</option>{/each}
        </select>
        <button aria-disabled={isBusy} onclick={mute}>Mute {person.username} for everyone</button>
      </div>
      <p class="hint">Nobody hears them until then. They can still do everything else.</p>

      {#if person.whereabouts}
        <div class="tools">
          <button
            aria-expanded={opened === 'remove'}
            onclick={() => (opened = opened === 'remove' ? undefined : 'remove')}
          >
            Remove from the lounge
          </button>
        </div>
        {#if opened === 'remove'}
          <div class="tools">
            <span>They can enter again at once.</span>
            <button aria-disabled={isBusy} onclick={remove}>
              Remove {person.username} now
            </button>
          </div>
        {/if}
      {/if}

      <div class="tools">
        <label for="{id}-ban">Ban for</label>
        <select id="{id}-ban" bind:value={banLength}>
          {#each banLengths as { label }, index (label)}<option value={index}>{label}</option>{/each}
        </select>
        <button
          aria-expanded={opened === 'ban'}
          onclick={() => (opened = opened === 'ban' ? undefined : 'ban')}
        >
          Ban
        </button>
      </div>
      {#if opened === 'ban'}
        <div class="tools">
          <span>This removes them, and they cannot enter until it is over.</span>
          <button aria-disabled={isBusy} onclick={ban}>
            Ban {person.username} {describe(banLengths[banLength]!)}
          </button>
        </div>
      {/if}
    {/if}
  {/if}
</div>

<style>
  .person,
  form {
    display: grid;
    gap: 0.5rem;
  }

  h3,
  p,
  ul {
    margin: 0;
  }

  h3:focus {
    outline: none;
  }

  ul {
    padding: 0;
    list-style: none;
  }

  .tools {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.5rem;
  }

  input,
  select {
    min-width: 0;
    max-width: 100%;
    padding: 0.5rem;
    font: inherit;
  }

  input {
    flex: 1;
  }

  label,
  [role='status'],
  [role='alert'] {
    font-weight: bold;
  }

  .hint {
    font-size: 0.875rem;
  }

  /* Still there for screen readers, which only notice a change to what they know. */
  [role='status']:empty,
  [role='alert']:empty {
    margin-top: -0.5rem;
  }
</style>
