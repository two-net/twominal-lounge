<script lang="ts">
  import { tick } from 'svelte'
  import { appKeys } from './keys.svelte'
  import { live } from './live.svelte'

  /**
   * What the user can do in a meeting room, or in the doorway of a closed one (MAP-9,
   * VOC-4).
   */
  let { focusMap }: { focusMap: () => void } = $props()

  const names = new Intl.ListFormat('en')

  let element: HTMLElement | undefined

  let door = $derived(live.doors.get(live.room ?? ''))
  /** Those who wait until someone in here lets them in. */
  let waiting = $derived(
    door?.knocks.filter((knock) => !knock.is_let_in).map(({ username }) => username) ?? [],
  )
  let isFull = $derived(live.isFull(live.room ?? live.doorway ?? ''))

  let news = $derived.by(() => {
    if (live.room) {
      if (!door) return ''
      if (!waiting.length) return `${live.room} is locked.`
      const knocking = `${names.format(waiting)} ${waiting.length === 1 ? 'is' : 'are'} knocking.`
      return isFull ? `${knocking} Nobody can come in, because the room is full.` : knocking
    }
    if (!live.doorway) return ''
    if (isFull) {
      return `${live.doorway} is full. It holds ${live.settings?.voice.max_people} people.`
    }
    if (live.canKnock) {
      return `${live.doorway} is locked. Press ${appKeys.label('interact_key')} to knock.`
    }
    if (!live.doors.has(live.doorway)) return ''
    return live.isLetIn
      ? 'You can go in now.'
      : 'You have knocked. Wait here until someone lets you in.'
  })

  // A button can disappear while it has the focus, which would then be lost.
  $effect.pre(() => {
    void [live.room, live.canKnock, isFull, waiting]
    const focused = document.activeElement
    if (!focused || !element?.contains(focused)) return
    tick().then(() => {
      if (!focused.isConnected) focusMap()
    })
  })
</script>

<div
  class="meeting-room"
  {@attach (attached) => {
    element = attached
  }}
>
  <p role="status">{news}</p>
  {#if live.room}
    <button onclick={() => live.lock(!door)}>{door ? 'Unlock' : 'Lock'} the room</button>
    {#if !isFull}
      {#each waiting as username (username)}
        <button onclick={() => live.letIn(username)}>Let in {username}</button>
      {/each}
    {/if}
  {:else if live.canKnock}
    <button onclick={() => live.knock()}>Knock</button>
  {/if}
</div>

<style>
  .meeting-room {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: center;
    gap: 0.5rem;
  }

  p {
    margin: 0;
    font-weight: bold;
  }
</style>
