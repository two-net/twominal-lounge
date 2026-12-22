<script lang="ts">
  import { names, pets, type PetKind } from './appearance'
  import PetPicture from './PetPicture.svelte'

  /**
   * Fields for a form. Nothing is chosen while `pet` is undefined, and null means
   * no pet.
   */
  let { pet = $bindable(), canHaveNone = false }: {
    pet: PetKind | null | undefined
    canHaveNone?: boolean
  } = $props()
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

<style>
  fieldset {
    justify-content: center;
  }

  label {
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
</style>
