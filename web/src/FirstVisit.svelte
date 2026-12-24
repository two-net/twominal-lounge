<script lang="ts">
  import { randomLook, type PetKind } from './appearance'
  import AvatarPicker from './AvatarPicker.svelte'
  import { live } from './live.svelte'
  import PetPicker from './PetPicker.svelte'
  import { post } from './post'

  /**
   * The two steps before the first visit (ACC-5). Nothing is saved until the end
   * of the second one.
   */
  const given = randomLook()
  let look = $state({ ...given })
  let pet = $state<PetKind>()
  let petNames = $state<Partial<Record<PetKind, string | null>>>({})
  let step = $state<'avatar' | 'pet'>('avatar')
  let isBusy = $state(false)
  /** Why it did not work. */
  let problem = $state('')

  function skipAvatar() {
    look = { ...given }
    step = 'pet'
  }

  async function enter(pet: PetKind | null) {
    if (isBusy) return
    isBusy = true
    problem = ''
    const chosen = pet && { kind: pet, name: petNames[pet] ?? '' }
    const result = await post('/appearance', { look, pet: chosen })
    problem = result.problem
    isBusy = false
    if (!problem) live.arrive()
  }

  function submit(event: SubmitEvent) {
    event.preventDefault()
    if (step === 'avatar') step = 'pet'
    else enter(pet ?? null)
  }

  function goBack() {
    if (!isBusy) step = 'avatar'
  }

  /** What was here before is gone, so tell screen readers about this. */
  function focus(heading: HTMLElement) {
    heading.focus()
  }
</script>

<form onsubmit={submit}>
  {#if step === 'avatar'}
    <h2 tabindex="-1" {@attach focus}>Choose your avatar</h2>
    <p>
      This is how everyone in the lounge sees you, and you can change it later. Skip this step to
      keep the avatar you started with.
    </p>
    <AvatarPicker bind:look />
    <div class="buttons">
      <button>Next</button>
      <button type="button" onclick={skipAvatar}>Skip</button>
    </div>
  {:else}
    <h2 tabindex="-1" {@attach focus}>Choose a pet</h2>
    <p>
      It follows you around the lounge. You can change it and its name later. Skip this step to come
      without a pet.
    </p>
    <PetPicker bind:pet bind:petNames />
    <p role="alert">{problem}</p>
    <div class="buttons">
      <button aria-disabled={isBusy}>{live.needsDeviceCheck ? 'Next' : 'Enter the lounge'}</button>
      <button type="button" aria-disabled={isBusy} onclick={() => enter(null)}>Skip</button>
      <button type="button" aria-disabled={isBusy} onclick={goBack}>Back</button>
    </div>
  {/if}
</form>

<style>
  [role='alert'] {
    font-weight: bold;
  }
</style>
