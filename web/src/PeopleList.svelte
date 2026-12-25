<script lang="ts">
  import { tick } from 'svelte'
  import { live, type Person } from './live.svelte'
  import { appear } from './motion.svelte'
  import { statuses } from './status'
  import StatusIcon from './StatusIcon.svelte'

  /**
   * Everyone in the lounge, and what the user can do with each of them (MAP-6, VOC-8, MOD-1,
   * MOD-2, MOD-4).
   */
  let { id, onwalk, onmessage, onreport, onmoderate, onclose }: {
    id: string
    onwalk: (username: string) => void
    onmessage: (username: string) => void
    onreport: (username: string) => void
    /** An admin wants to do something about someone. */
    onmoderate: (username: string) => void
    onclose: () => void
  } = $props()

  const { compare } = new Intl.Collator('en')

  let filter = $state('')
  /** How many people the filter has found, for screen readers. */
  let found = $state('')
  /** Whose actions show. */
  let opened = $state('')
  /** Whose entry had the focus last. */
  let latest = $state('')
  /** What has become of blocking someone, and whether it did not work. */
  let blockNews = $state({ text: '', isProblem: false })
  let isBlocking = false

  /**
   * The user comes first, and then everyone by name. So nobody changes their place in the
   * list by walking around.
   */
  let shown = $derived.by(() => {
    const text = filter.trim().toLowerCase()
    const matches = live.people.filter(({ username }) => username.toLowerCase().includes(text))
    const isOther = (person: Person) => Number(person.username !== live.username)
    return matches.sort((a, b) => isOther(a) - isOther(b) || compare(a.username, b.username))
  })
  /** The one entry that Tab leads to. The arrow keys lead to the others. */
  let tabStop = $derived.by(() => {
    const others = shown.filter(({ username }) => username !== live.username)
    return (others.find(({ username }) => username === latest) ?? others[0])?.username
  })

  /** How loud the user wants to hear the person whose actions show. */
  let volume = $derived(live.voice.volumeOf(opened))
  let connected = $derived(new Set(live.voice.connections.map(({ username }) => username)))

  let field: HTMLInputElement
  let list: HTMLElement | undefined

  /** The entries that can have the focus, which are all but the one of the user. */
  const entries = () => [...list!.querySelectorAll<HTMLElement>('.entry')]

  /** Which entry something in the list belongs to, or -1. */
  function entryIndex(element: Element | null) {
    const item = list?.contains(element) ? element!.closest('li') : null
    return item ? entries().findIndex((entry) => item.contains(entry)) : -1
  }

  // Someone can leave while the focus is on their entry. It would then be lost, so it goes
  // to whoever takes their place.
  $effect.pre(() => {
    const stay = new Set(shown.map(({ username }) => username))
    const index = entryIndex(document.activeElement)
    if (index < 0 || stay.has(entries()[index]!.dataset.username!)) return
    tick().then(() => {
      const left = entries()
      const next = left[Math.min(index, left.length - 1)] ?? field
      next.focus()
    })
  })

  function setFilter(text: string) {
    filter = text
    // Not when people come and go, or screen readers would never stop talking.
    found = text.trim() && `${shown.length} of ${live.people.length} people`
  }

  function toggle(username: string) {
    opened = opened === username ? '' : username
    // Safari does not focus buttons on a click.
    latest = username
  }

  async function toggleBlock(username: string) {
    if (isBlocking) return
    isBlocking = true
    const isBlocked = !live.blocked.has(username)
    const problem = await live.setBlock(username, isBlocked)
    isBlocking = false
    const done = isBlocked
      ? `You have blocked ${username}, who is not told.`
      : `You have unblocked ${username}.`
    blockNews = { text: problem || done, isProblem: !!problem }
  }

  function press(event: KeyboardEvent) {
    if (event.ctrlKey || event.metaKey || event.altKey) return
    if (event.key === 'Escape') return onclose()
    // The arrow keys change the volume there.
    if (event.target instanceof HTMLInputElement && event.target.type === 'range') return
    const isInField = event.target === field
    const index = entryIndex(event.target as Element)
    if (index < 0 && !isInField) return

    let next: HTMLElement | undefined
    if (event.key === 'ArrowDown') next = entries()[index + 1]
    // The field is above the first entry.
    else if (event.key === 'ArrowUp' && !isInField) next = entries()[index - 1] ?? field
    // In the field, these belong to the text.
    else if (event.key === 'Home' && !isInField) next = entries()[0]
    else if (event.key === 'End' && !isInField) next = entries().at(-1)
    if (!next) return
    event.preventDefault()
    next.focus()
  }
</script>

{#snippet details(person: Person)}
  <span class="details">
    <StatusIcon status={person.status} />
    {statuses[person.status].label} · {live.areas.get(person.username)}
    {#if connected.has(person.username)}<span>· <strong>Connected</strong></span>{/if}
    {#if live.blocked.has(person.username)}<span>· <strong>Blocked</strong></span>{/if}
  </span>
{/snippet}

<!-- Everything that can have the focus in here is a button or a field. This only adds keys. -->
<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<section {id} aria-labelledby="people-title" onkeydown={press} in:appear={{ x: 16 }}>
  <header>
    <h2 id="people-title">People ({live.people.length})</h2>
    <button onclick={onclose}>Close<span class="for-screen-readers"> the people list</span></button>
  </header>
  <label for="people-filter">Find by name</label>
  <input
    id="people-filter"
    type="search"
    autocomplete="off"
    autocapitalize="none"
    spellcheck="false"
    aria-describedby="people-hint"
    bind:value={() => filter, setFilter}
    {@attach (element) => {
      field = element
      field.focus()
    }}
  />
  <p id="people-hint">The up and down arrow keys move through the list.</p>
  <p class="for-screen-readers" role="status">{found}</p>
  <p class="news" role="status">{blockNews.isProblem ? '' : blockNews.text}</p>
  <p class="news" role="alert">{blockNews.isProblem ? blockNews.text : ''}</p>

  <!-- Safari only calls it a list with this role, because it has no bullets. -->
  <ul
    role="list"
    {@attach (element) => {
      list = element
    }}
  >
    {#each shown as person (person.username)}
      <li>
        {#if person.username === live.username}
          <div class="user">
            <span><strong>{person.username}</strong> (you)</span>
            {@render details(person)}
          </div>
        {:else}
          <button
            class="entry"
            data-username={person.username}
            tabindex={person.username === tabStop ? 0 : -1}
            aria-expanded={person.username === opened}
            onclick={() => toggle(person.username)}
            onfocus={() => (latest = person.username)}
          >
            <strong>{person.username}</strong>
            {@render details(person)}
          </button>
          {#if person.username === opened}
            <!-- What else a user can do with someone goes here too. -->
            <div
              class="actions"
              {@attach (element) => element.scrollIntoView({ block: 'nearest' })}
            >
              <button onclick={() => onwalk(person.username)}>Walk to {person.username}</button>
              <button onclick={() => onmessage(person.username)}>Message {person.username}</button>
              <button
                onclick={() => live.voice.setVolume(person.username, { isMuted: !volume.isMuted })}
              >
                {volume.isMuted ? 'Unmute' : 'Mute'} {person.username} for me
              </button>
              <button onclick={() => toggleBlock(person.username)}>
                {live.blocked.has(person.username) ? 'Unblock' : 'Block'} {person.username}
              </button>
              <button onclick={() => onreport(person.username)}>Report {person.username}</button>
              {#if live.isAdmin}
                <button onclick={() => onmoderate(person.username)}>
                  Moderate {person.username}
                </button>
              {/if}
              <label>
                Volume for me
                <input
                  type="range"
                  min="0"
                  max="100"
                  step="5"
                  disabled={volume.isMuted}
                  bind:value={
                    () => Math.round(volume.level * 100),
                    (percent) => live.voice.setVolume(person.username, { level: percent / 100 })
                  }
                />
              </label>
            </div>
          {/if}
        {/if}
      </li>
    {:else}
      <li class="nobody">Nobody here has a name with “{filter.trim()}”.</li>
    {/each}
  </ul>
</section>

<style>
  section {
    display: flex;
    flex-direction: column;
    width: 18rem;
    max-width: 50%;
    box-sizing: border-box;
    padding-top: 0.75rem;
    border-inline-start: 1px solid GrayText;
  }

  /* Below the map, and not beside it. */
  @media (max-width: 40rem) {
    section {
      flex: 0 0 26rem;
      width: auto;
      max-width: none;
      border-block-start: 1px solid GrayText;
      border-inline-start: 0;
    }
  }

  section > :not(ul) {
    margin-inline: 0.75rem;
  }

  header {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 0.5rem;
    margin-bottom: 0.75rem;
  }

  h2 {
    margin: 0;
    font-size: 1.25rem;
  }

  input {
    font: inherit;
    margin-block: 0.25rem;
    padding: 0.375rem 0.5rem;
  }

  p {
    margin-block: 0 0.5rem;
    font-size: 0.875rem;
  }

  .news {
    font-weight: bold;
    overflow-wrap: anywhere;
  }

  /* Still there for screen readers, which only notice a change to what they know. */
  .news:empty {
    margin: 0;
  }

  ul {
    flex: 1;
    min-height: 0;
    margin: 0;
    padding: 0;
    overflow-y: auto;
    list-style: none;
  }

  li {
    border-top: 1px solid color-mix(in srgb, currentColor 20%, transparent);
    overflow-wrap: anywhere;
  }

  .user,
  .entry,
  .nobody {
    padding: 0.5rem 0.75rem;
  }

  .user,
  .entry {
    display: grid;
    gap: 0.125rem;
  }

  .entry {
    width: 100%;
    border: 0;
    background: none;
    color: inherit;
    text-align: start;
    cursor: pointer;
  }

  .entry:hover,
  .entry[aria-expanded='true'] {
    background: color-mix(in srgb, currentColor 10%, transparent);
  }

  /* Inside, because the list cuts off what is around it. */
  .entry:focus-visible {
    outline-offset: -3px;
  }

  .details {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.375rem;
    font-size: 0.875rem;
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
    padding: 0.5rem 0.75rem 0.75rem;
  }

  .actions label {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    font-size: 0.875rem;
  }

  .actions input {
    flex: 1;
    min-width: 0;
    margin: 0;
    padding: 0;
  }
</style>
