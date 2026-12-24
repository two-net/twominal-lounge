<script lang="ts">
  import { MAX_PET_NAME, names, pets, type PetKind } from './appearance'
  import { lengthOf } from './chat.svelte'
  import PetPicture from './PetPicture.svelte'

  /**
   * Fields for a form. Nothing is chosen while `pet` is undefined, and null means
   * no pet. Each kind keeps the name that it has here, also while another one is chosen.
   */
  let { pet = $bindable(), petNames = $bindable(), canHaveNone = false }: {
    pet: PetKind | null | undefined
    petNames: Partial<Record<PetKind, string | null>>
    canHaveNone?: boolean
  } = $props()

  const id = $props.id()

  let tooLong = $derived(pet ? lengthOf(petNames[pet] ?? '') - MAX_PET_NAME : 0)

  /** Browsers count some characters as two, so they cannot check this by themselves. */
  function check(field: HTMLInputElement) {
    const most = `A name has at most ${MAX_PET_NAME} characters.`
    field.setCustomValidity(tooLong > 0 ? most : '')
  }
</script>

<fieldset>
  <legend class="for-screen-readers">Pet</legend>
  {#each names(pets) as kind (kind)}
    <label>
      <span class="floor"><PetPicture {kind} /></span>
      <span><input type="radio" name="pet" value={kind} required bind:group={pet} /> {pets[kind].label}</span>
    </label>
  {/each}
  {#if canHaveNone}
    <label>
      <span class="floor"></span>
      <span><input type="radio" name="pet" value={null} required bind:group={pet} /> No pet</span>
    </label>
  {/if}
</fieldset>

{#if pet}
  <p class="name">
    <label for={id}>Name of your {pets[pet].label.toLowerCase()} (optional)</label>
    <input
      {id}
      type="text"
      autocomplete="off"
      aria-describedby="{id}-hint"
      bind:value={petNames[pet]}
      {@attach check}
    />
    <span id="{id}-hint" role="status">
      {#if tooLong > 0}
        This is {tooLong} {tooLong === 1 ? 'character' : 'characters'} too long.
      {:else}
        Everyone can see it by pointing at your pet.
      {/if}
    </span>
  </p>
{/if}

<style>
  fieldset {
    justify-content: center;
  }

  fieldset label {
    flex-direction: column;
    width: 8rem;
    box-sizing: border-box;
  }

  .floor {
    width: 6rem;
    height: 6rem;
    padding: 0.25rem;
    box-sizing: border-box;
  }

  .name {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 0.375rem;
  }

  .name input {
    width: 16rem;
    max-width: 100%;
    box-sizing: border-box;
    padding: 0.5rem;
    font: inherit;
  }
</style>
