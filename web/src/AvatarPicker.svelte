<script lang="ts">
  import {
    hairColors,
    hairs,
    names,
    outfitColors,
    outfits,
    skins,
    type Look,
  } from './appearance'
  import AvatarPicture from './AvatarPicture.svelte'

  /** Fields for a form. Every part goes with every other (MAP-8). */
  let { look = $bindable() }: { look: Look } = $props()
</script>

{#snippet radio(part: keyof Look, name: string)}
  <input
    type="radio"
    name={part}
    value={name}
    checked={look[part] === name}
    onchange={() => (look = { ...look, [part]: name })}
  />
{/snippet}

<!-- `part` is the part that is chosen here, and each picture shows one choice. -->
{#snippet pictures(legend: string, part: 'hair' | 'outfit', choices: Record<string, { label: string }>)}
  <fieldset>
    <legend>{legend}</legend>
    {#each names(choices) as name (name)}
      <label class="picture">
        <span class="floor"><AvatarPicture look={{ ...look, [part]: name }} /></span>
        <span>{@render radio(part, name)} {choices[name]!.label}</span>
      </label>
    {/each}
  </fieldset>
{/snippet}

{#snippet colors(
  legend: string,
  part: 'skin' | 'hair_color' | 'outfit_color',
  choices: Record<string, { label: string; color: string }>,
)}
  <fieldset>
    <legend>{legend}</legend>
    {#each names(choices) as name (name)}
      <label>
        {@render radio(part, name)}
        <span class="color" style:background={choices[name]!.color}></span>
        {choices[name]!.label}
      </label>
    {/each}
  </fieldset>
{/snippet}

<div class="picker">
  <div class="preview floor"><AvatarPicture {look} /></div>
  <div>
    {@render colors('Skin', 'skin', skins)}
    {@render pictures('Hair', 'hair', hairs)}
    {@render colors('Hair color', 'hair_color', hairColors)}
    {@render pictures('Outfit', 'outfit', outfits)}
    {@render colors('Outfit color', 'outfit_color', outfitColors)}
  </div>
</div>

<style>
  .picker {
    display: grid;
    grid-template-columns: 9rem 1fr;
    align-items: start;
    gap: 1.5rem;
    text-align: start;
  }

  .preview {
    padding: 0.75rem;
  }

  /* Stays in view, so that every change can be seen, unless it would cover most of the window. */
  @media (min-height: 30rem) {
    .preview {
      position: sticky;
      top: 1rem;
    }
  }

  .picture {
    flex-direction: column;
    width: 6rem;
    box-sizing: border-box;
    padding-inline: 0;
    white-space: nowrap;
  }

  .picture .floor {
    width: 3.25rem;
    padding: 0.25rem;
  }

  .color {
    width: 1.25rem;
    height: 1.25rem;
    border: 1px solid GrayText;
    border-radius: 50%;
  }

  @media (max-width: 32rem) {
    .picker {
      grid-template-columns: 1fr;
    }

    .preview {
      width: 6rem;
      margin: 0 auto;
      z-index: 1;
    }

    /* Below the preview, or that would cover what has the focus. */
    label {
      scroll-margin-top: 11rem;
    }

    input {
      scroll-margin-top: 13rem;
    }
  }
</style>
