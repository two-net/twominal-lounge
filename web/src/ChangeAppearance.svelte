<script lang="ts">
  import type { Appearance } from './appearance'
  import AvatarPicker from './AvatarPicker.svelte'
  import { live } from './live.svelte'
  import { appear } from './motion.svelte'
  import News from './News.svelte'
  import PetPicker from './PetPicker.svelte'
  import { post } from './post'

  /** Changes the avatar or the pet of a user who is in the lounge. */
  let { part, current, onclose }: {
    part: 'avatar' | 'pet'
    current: Appearance
    onclose: () => void
  } = $props()

  // Only the start: what is chosen here must not change while the dialog is open.
  // svelte-ignore state_referenced_locally
  let { look, pet } = $state({ look: { ...current.look }, pet: current.pet?.kind ?? null })
  let petNames = $state({ ...live.petNames })
  let isBusy = $state(false)
  /** Why it did not work. */
  let problem = $state('')
  let dialog: HTMLDialogElement

  /** The service then shows the change to everyone, and to this app too. */
  async function submit(event: SubmitEvent) {
    event.preventDefault()
    if (isBusy) return
    isBusy = true
    problem = ''
    // Without a name, the pet keeps the one that it has.
    const name = part === 'pet' && pet ? (petNames[pet] ?? '') : undefined
    const result = await post('/appearance', { look, pet: pet && { kind: pet, name } })
    problem = result.problem
    isBusy = false
    if (!problem) dialog.close()
  }

  /** The browser then keeps the focus inside, and gives it back at the end. */
  function open(element: HTMLDialogElement) {
    dialog = element
    dialog.showModal()
    // Otherwise it is on the first choice, whatever the user has now.
    dialog.querySelector<HTMLInputElement>(':checked')?.focus()
  }
</script>

<dialog aria-labelledby="change-title" {onclose} {@attach open} in:appear={{ y: 12 }}>
  <h2 id="change-title">{part === 'avatar' ? 'Change your avatar' : 'Change your pet'}</h2>
  <form onsubmit={submit}>
    {#if part === 'avatar'}
      <AvatarPicker bind:look />
    {:else}
      <PetPicker bind:pet bind:petNames canHaveNone />
    {/if}
    <p role="alert">{problem}</p>
    <div class="buttons">
      <button aria-disabled={isBusy}>Save</button>
      <button type="button" onclick={() => dialog.close()}>Cancel</button>
    </div>
  </form>
  <News />
</dialog>

<style>
  dialog {
    width: 40rem;
    max-width: calc(100vw - 2rem);
    box-sizing: border-box;
    padding-bottom: 0;
    scroll-padding-bottom: 5rem;
  }

  h2 {
    margin-top: 0;
  }

  [role='alert'] {
    font-weight: bold;
  }
</style>
