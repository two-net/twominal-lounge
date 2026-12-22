<script lang="ts">
  import { hairColors, outfitColors, skins, type Look } from './appearance'

  /** An avatar from the front. Whatever is around it has to say who it is. */
  let { look }: { look: Look } = $props()

  const INK = '#2e2636'
  const DENIM = '#5a6a8c'
  const CREAM = '#fbf6ea'

  let skin = $derived(skins[look.skin].color)
  let hair = $derived(hairColors[look.hair_color].color)
  let outfit = $derived(outfitColors[look.outfit_color].color)

  let hasShortSleeves = $derived(look.outfit === 't_shirt' || look.outfit === 'dress')
  let sleeves = $derived(look.outfit === 'overalls' ? CREAM : outfit)
  let stripe = $derived(look.outfit_color === 'white' ? '#b9c3d6' : CREAM)
  let trousers = $derived(look.outfit === 'suit' || look.outfit === 'overalls' ? outfit : DENIM)
</script>

{#snippet line(path: string, color: string)}
  <path d={path} stroke={INK} stroke-width="8.5" />
  <path d={path} stroke={color} stroke-width="5" />
{/snippet}

<!-- From back to front, so that each part can be combined with every other. -->
<svg viewBox="0 0 64 88" aria-hidden="true">
  <ellipse cx="32" cy="83" rx="17" ry="4" fill="#000" opacity="0.18" />
  <g fill="none" stroke={INK} stroke-width="2" stroke-linejoin="round" stroke-linecap="round">
    <g fill={hair}>
      {#if look.hair === 'bob'}
        <path d="M12 32C10 16 20 9 32 9S54 16 52 32C52 40 54 46 51 50H13C10 46 12 40 12 32Z" />
      {:else if look.hair === 'long'}
        <path d="M12 32C10 16 20 9 32 9S54 16 52 32C52 46 57 58 53 67C46 70 18 70 11 67C7 58 12 46 12 32Z" />
      {:else if look.hair === 'ponytail'}
        <path d="M44 16C54 10 62 18 60 30C59 38 61 44 56 51C50 46 53 36 48 28Z" />
      {:else if look.hair === 'bun'}
        <circle cx="32" cy="9" r="7.5" />
      {/if}
    </g>

    {#if look.outfit === 'dress'}
      {@render line('M27 70V79', skin)}
      {@render line('M37 70V79', skin)}
    {:else}
      {@render line('M27 66V79', trousers)}
      {@render line('M37 66V79', trousers)}
    {/if}
    <path fill={INK} d="M21 82C21 78 24 77 27 77S31 79 31 82ZM33 82C33 79 34 77 37 77S43 78 43 82Z" />

    {@render line('M20 54L15 66', skin)}
    {@render line('M44 54L49 66', skin)}
    {#if hasShortSleeves}
      {@render line('M21 53L18.5 58', sleeves)}
      {@render line('M43 53L45.5 58', sleeves)}
    {:else}
      {@render line('M21 53L16.5 63', sleeves)}
      {@render line('M43 53L47.5 63', sleeves)}
    {/if}

    {#if look.outfit === 'dress'}
      <path fill={outfit} d="M22 48H42L43 58L47 69C41 72 23 72 17 69L21 58Z" />
      <path d="M21.5 59C28 61 36 61 42.5 59" />
    {:else}
      <path fill={sleeves} d="M22 48H42C44 56 44 63 43 70H21C20 63 20 56 22 48Z" />
    {/if}
    {#if look.outfit === 't_shirt'}
      <path fill={stripe} stroke="none" d="M22 57.5H42.6V62H21.4Z" />
    {:else if look.outfit === 'hoodie'}
      <path d="M26 69L28 62H36L38 69" />
      <path stroke={CREAM} d="M29 51V57M35 51V56" />
      <path fill={outfit} d="M19 49C22 43 42 43 45 49C41 54 23 54 19 49Z" />
    {:else if look.outfit === 'jacket'}
      <path fill={CREAM} d="M28 48H36L37 70H27Z" />
      <path d="M22 65H27M37 65H42" />
    {:else if look.outfit === 'suit'}
      <path fill={CREAM} d="M26 48H38L32 61Z" />
      <path fill={INK} stroke="none" d="M30.5 49H33.5L34 57L32 60.5L30 57Z" />
      <path d="M32 61V70" />
      <circle cx="35.5" cy="65" r="0.6" fill={INK} />
    {:else if look.outfit === 'overalls'}
      <path fill={outfit} d="M26 56H38V61H43.4L43 70H21L20.6 61H26Z" />
      <path stroke={INK} stroke-width="4.5" d="M27 56L24.5 49M37 56L39.5 49" />
      <path stroke={outfit} stroke-width="2.5" d="M27 57L24.5 49M37 57L39.5 49" />
    {/if}

    <g fill={skin}>
      <circle cx="15" cy="34" r="3.5" />
      <circle cx="49" cy="34" r="3.5" />
      <ellipse cx="32" cy="32" rx="17.5" ry="16.5" />
    </g>
    <g fill={INK} stroke="none">
      <ellipse cx="25.5" cy="35" rx="2.1" ry="2.9" />
      <ellipse cx="38.5" cy="35" rx="2.1" ry="2.9" />
    </g>
    <g fill="#fff" stroke="none">
      <circle cx="26.2" cy="34" r="0.8" />
      <circle cx="39.2" cy="34" r="0.8" />
    </g>
    <g fill="#e8536b" stroke="none" opacity="0.35">
      <ellipse cx="21.5" cy="40" rx="2.6" ry="1.6" />
      <ellipse cx="42.5" cy="40" rx="2.6" ry="1.6" />
    </g>
    <path stroke-width="1.6" d="M29.5 41C31 42.6 33 42.6 34.5 41" />

    <g fill={hair}>
      {#if look.hair === 'short'}
        <path d="M14 34C11 17 21 10 32 10S53 17 50 34C47 31 46 27 45 24C38 28 28 27 22 22C19 25 17 29 14 34Z" />
      {:else if look.hair === 'spiky'}
        <path d="M14 34L9 24L15 23L12 13L21 15L25 6L32 12L41 5L43 14L52 12L49 22L55 25L50 34C48 30 47 28 45 26L40 29L35 24L29 29L23 24C19 27 17 30 14 34Z" />
      {:else if look.hair === 'curly'}
        <path d="M14 36A5 5 0 0 1 10 28A6 6 0 0 1 13 18A7 7 0 0 1 24 11A8 8 0 0 1 39 10A7 7 0 0 1 51 18A6 6 0 0 1 54 28A5 5 0 0 1 50 36A5 5 0 0 1 45 27A5 5 0 0 1 36 26A5 5 0 0 1 27 26A5 5 0 0 1 19 27A5 5 0 0 1 14 36Z" />
      {:else if look.hair === 'bob'}
        <path d="M13 36C10 17 21 10 32 10S54 17 51 36C48 35 47 32 47 29C38 31 26 31 17 29C17 32 16 35 13 36Z" />
      {:else if look.hair === 'long'}
        <path d="M13 38C9 17 21 10 32 10S55 17 51 38C48 35 46 30 44 27C39 25 34 21 32 16C30 21 25 25 20 27C18 30 16 35 13 38Z" />
      {:else if look.hair === 'ponytail'}
        <path d="M14 33C12 17 21 10 32 10S52 17 50 33C49 29 47 26 44 23C35 24 26 25 19 26C17 28 15 30 14 33Z" />
      {:else if look.hair === 'bun'}
        <path d="M14 33C12 17 21 11 32 11S52 17 50 33C48 26 42 21 32 21S16 26 14 33Z" />
      {/if}
    </g>
  </g>
</svg>

<style>
  svg {
    display: block;
    width: 100%;
  }
</style>
