<script lang="ts">
  import { keepFocus } from './focus'
  import { live } from './live.svelte'

  /** Everyone who the user has blocked, also those who are offline, and the way to undo it (MOD-1). */

  const id = $props.id()

  const { compare } = new Intl.Collator('en')

  let blocked = $derived([...live.blocked].sort(compare))
  /** What has become of the last change, and whether it did not work. */
  let news = $state({ text: '', isProblem: false })
  let isChanging = false

  let group: HTMLElement
  let title: HTMLElement

  /** The entry goes away with its button, so the focus moves on to another one. */
  const fallback = () => group.querySelector<HTMLElement>('li button') ?? title

  async function unblock(username: string) {
    if (isChanging) return
    isChanging = true
    const problem = await live.setBlock(username, false)
    isChanging = false
    news = { text: problem || `You have unblocked ${username}.`, isProblem: !!problem }
  }
</script>

<div
  class="blocked"
  role="group"
  aria-labelledby="{id}-name"
  aria-describedby="{id}-hint"
  {@attach (element) => {
    group = element
  }}
  {@attach keepFocus(fallback)}
>
  <p
    id="{id}-name"
    class="name"
    tabindex="-1"
    {@attach (element) => {
      title = element
    }}
  >
    Blocked people
  </p>
  <p id="{id}-hint" class="hint">
    You and someone you have blocked cannot hear, see, message or attack each other, and you do not
    get what they write to the lounge. They are not told. You can block people in the people list and
    in a direct chat.
  </p>
  {#if blocked.length}
    <!-- Safari only calls it a list with this role, because it has no bullets. -->
    <ul role="list">
      {#each blocked as username (username)}
        <li>
          <span>{username}</span>
          <button type="button" onclick={() => unblock(username)}>
            Unblock<span class="for-screen-readers">{` ${username}`}</span>
          </button>
        </li>
      {/each}
    </ul>
  {:else}
    <p>You have not blocked anyone.</p>
  {/if}
  <p role="status">{news.isProblem ? '' : news.text}</p>
  <p role="alert">{news.isProblem ? news.text : ''}</p>
</div>

<style>
  /* Like the keys above */
  .blocked {
    display: grid;
    gap: 0.5rem;
    max-width: 26rem;
    margin: 1.5rem auto;
    text-align: start;
  }

  ul {
    display: grid;
    gap: 0.375rem;
    margin: 0;
    padding: 0;
    list-style: none;
  }

  li {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.75rem;
    overflow-wrap: anywhere;
  }

  li button {
    padding-block: 0.25rem;
  }

  p {
    margin: 0;
  }

  .name,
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
