<script lang="ts">
  import { hairColors, outfitColors, skins, type Look } from './appearance'
  import type { Gesture } from './emotes'

  /** An avatar. Whatever is around it has to say who it is. */
  let { look, view = 'front', stride = 0, isSitting = false, gesture }: {
    look: Look
    /** From the side, the avatar looks to the right. */
    view?: 'front' | 'back' | 'side'
    /** Which leg is ahead or up while walking. */
    stride?: -1 | 0 | 1
    /** Whether the avatar sits, on something that is drawn separately. */
    isSitting?: boolean
    /** What the arms and the face do instead of hanging down and smiling. */
    gesture?: Gesture
  } = $props()

  const INK = '#2e2636'
  const DENIM = '#5a6a8c'
  const CREAM = '#fbf6ea'
  const MOUTH = '#a33a50'

  let skin = $derived(skins[look.skin].color)
  let hair = $derived(hairColors[look.hair_color].color)
  let outfit = $derived(outfitColors[look.outfit_color].color)

  let hasShortSleeves = $derived(look.outfit === 't_shirt' || look.outfit === 'dress')
  let sleeves = $derived(look.outfit === 'overalls' ? CREAM : outfit)
  let stripe = $derived(look.outfit_color === 'white' ? '#b9c3d6' : CREAM)
  let trousers = $derived(look.outfit === 'suit' || look.outfit === 'overalls' ? outfit : DENIM)

  let step = $derived(gesture?.stride ?? stride)
  /** How far the leg on the left of the picture is up, and then the other one. */
  let up = $derived([step === 1 ? 4 : 0, step === -1 ? 4 : 0] as const)
  let face = $derived(gesture?.face)

  /** Legs and arms that swing out do not reach as far down. */
  const lift = (ahead: number) => Math.abs(ahead) / 4
</script>

{#snippet line(path: string, color: string)}
  <path d={path} stroke={INK} stroke-width="8.5" />
  <path d={path} stroke={color} stroke-width="5" />
{/snippet}

<!-- The leg on the left of the picture. The arm on the same side goes the other way. -->
{#snippet leg(up: number)}
  {#if look.outfit === 'dress'}
    {@render line(`M27 70V${79 - up}`, skin)}
  {:else}
    {@render line(`M27 66V${79 - up}`, trousers)}
  {/if}
  <path fill={INK} transform="translate(0 {-up})" d="M21 82C21 78 24 77 27 77S31 79 31 82Z" />
{/snippet}

{#snippet arm(up: number)}
  {@render line(`M20 54L15 ${66 - up}`, skin)}
  {#if hasShortSleeves}
    {@render line('M21 53L18.5 58', sleeves)}
  {:else}
    {@render line(`M21 53L16.5 ${63 - up}`, sleeves)}
  {/if}
{/snippet}

<!-- An arm in any position. The sleeve is the first part of it. -->
{#snippet bentArm(path: string)}
  {@render line(path, skin)}
  <g stroke-dasharray="{hasShortSleeves ? 35 : 76} 200">
    <path d={path} pathLength="100" stroke={INK} stroke-width="8.5" />
    <path d={path} pathLength="100" stroke={sleeves} stroke-width="5" />
  </g>
{/snippet}

{#snippet bentArms([left, right]: Gesture['front'])}
  <!-- From behind, the arms change sides. -->
  <g transform={view === 'back' ? 'matrix(-1 0 0 1 64 0)' : undefined}>
    {@render bentArm(left)}
    {@render bentArm(right)}
  </g>
{/snippet}

<!-- Sitting, seen from the front: the thigh comes towards us. -->
{#snippet bentLeg()}
  {@render line('M25.5 70L24 74', look.outfit === 'dress' ? skin : trousers)}
  <path fill={INK} d="M18 80C18 76 21 75 24 75S28.5 77 28.5 80Z" />
{/snippet}

{#snippet bentSideLeg(offset: number)}
  <g transform="translate({offset} 0)">
    {@render line('M32 68H43V74', look.outfit === 'dress' ? skin : trousers)}
    <path fill={INK} d="M38.5 79C38.5 75 40 74 43 74S50 76 50 79Z" />
  </g>
{/snippet}

<!-- What flies off to the left. -->
{#snippet marks({ marks, isFurther }: Gesture)}
  {#if marks === 'laugh'}
    <path
      stroke-width="2.2"
      transform={isFurther ? 'translate(-2 -1.5)' : undefined}
      d="M9 21L5 18M8 28H3.5"
    />
  {:else if marks === 'clap'}
    <path stroke-width="2.2" d="M9 53L5 50M8.5 59H4M9 65L5 68" />
  {:else if marks === 'tears'}
    <path
      fill="#6fc3e6"
      stroke-width="1.4"
      transform={isFurther ? 'translate(-2 8)' : undefined}
      d="M9 31C13 36 12 39 9 39S5 36 9 31Z"
    />
  {:else if marks === 'stars'}
    <path
      fill="#ffd34d"
      stroke-width="1.4"
      transform={isFurther ? 'translate(3 -8)' : undefined}
      d="M7 11L8.6 15.4L13 17L8.6 18.6L7 23L5.4 18.6L1 17L5.4 15.4Z"
    />
  {/if}
{/snippet}

<!-- From the side, `ahead` is how far the foot or the hand is in front of the body. -->
{#snippet sideLeg(ahead: number)}
  {#if look.outfit === 'dress'}
    {@render line(`M32 69L${32 + ahead} ${79 - lift(ahead)}`, skin)}
  {:else}
    {@render line(`M32 67L${32 + ahead} ${79 - lift(ahead)}`, trousers)}
  {/if}
  <path
    fill={INK}
    transform="translate({ahead} {-lift(ahead)})"
    d="M27.5 82C27.5 78 29 77 32 77S39 79 39 82Z"
  />
{/snippet}

{#snippet sideArm(ahead: number)}
  {@render line(`M32 54L${32 + ahead} ${67 - lift(ahead)}`, skin)}
  {#if hasShortSleeves}
    {@render line(`M32 53.5L${32 + ahead * 0.35} 58`, sleeves)}
  {:else}
    {@render line(`M32 53.5L${32 + ahead * 0.75} ${64 - lift(ahead)}`, sleeves)}
  {/if}
{/snippet}

<!-- From back to front, so that each part can be combined with every other. -->
<svg viewBox="0 0 64 88" aria-hidden="true">
  <!-- The seat has a shadow of its own, and the map draws the one of an emote or a fight. -->
  {#if !isSitting && !gesture}
    <ellipse cx="32" cy="83" rx="17" ry="4" fill="#000" opacity="0.18" />
  {/if}
  <g
    fill="none"
    stroke={INK}
    stroke-width="2"
    stroke-linejoin="round"
    stroke-linecap="round"
    transform={isSitting ? 'translate(0 5)' : undefined}
  >
    {#if view === 'side'}
      <g fill={hair}>
        {#if look.hair === 'ponytail'}
          <path d="M19 19C8 15 2 24 4 34C5 42 3 47 7 54C14 49 16 39 20 31Z" />
        {:else if look.hair === 'bun'}
          <circle cx="20" cy="12" r="7.5" />
        {/if}
      </g>

      {#if gesture}
        {@render bentArm(gesture.side[0])}
      {:else}
        {@render sideArm(9 * stride)}
      {/if}
      {#if isSitting}
        {@render bentSideLeg(2)}
        {@render bentSideLeg(0)}
      {:else}
        {@render sideLeg(-9 * step)}
        {@render sideLeg(9 * step)}
      {/if}

      {#if look.outfit === 'dress'}
        <path fill={outfit} d="M25 48H39L40 58L44 69C38 72 26 72 20 69L24 58Z" />
        <path d="M24.4 59C28 61 36 61 39.8 59" />
      {:else}
        <path fill={sleeves} d="M25 48H39C41 56 41 63 40 70H24C23 63 23 56 25 48Z" />
      {/if}
      {#if look.outfit === 't_shirt'}
        <path fill={stripe} stroke="none" d="M24.6 57.5H39.4V62H24.6Z" />
      {:else if look.outfit === 'hoodie'}
        <path fill={outfit} d="M17 49C20 44 38 43 41 49C36 53 28 55 22 57C18 56 16 53 17 49Z" />
      {:else if look.outfit === 'jacket'}
        <path fill={CREAM} d="M36.5 48H39C40.6 56 40.8 63 40 70H37.5Z" />
        <path d="M24 65H29" />
      {:else if look.outfit === 'suit'}
        <path fill={CREAM} d="M35 48H39L40 57Z" />
      {:else if look.outfit === 'overalls'}
        <path fill={outfit} d="M34 56H40.2C40.6 61 40.5 66 40 70H24C23.6 67 23.4 64 23.4 61H34Z" />
        <path stroke={INK} stroke-width="4.5" d="M36.5 56L33 49" />
        <path stroke={outfit} stroke-width="2.5" d="M36.5 57L33 49" />
      {/if}
      {#if !gesture}
        {@render sideArm(-9 * stride)}
      {:else if gesture.over !== 'head'}
        {@render bentArm(gesture.side[1])}
      {/if}

      <g fill={skin}>
        <path d="M32 15.5C42 15.5 49 22 49 31C51 33 52 35.5 49 36.5C48 44 41 48.5 32 48.5S15 42 15 32S22 15.5 32 15.5Z" />
        <path d="M31 31C27 29 24.5 32 26 35.5C27 38.5 30.5 38.5 31.5 36" />
      </g>
      {#if face === 'laugh'}
        <path d="M39.5 34.5Q42.5 30.5 45.5 34.5" />
      {:else if face === 'cry'}
        <path d="M39.5 33.5Q42.5 36.5 45.5 33.5" />
      {:else if face === 'hurt'}
        <path d="M40 31.5L45 35.5M45 31.5L40 35.5" />
      {:else}
        <ellipse cx="42.5" cy="33.5" rx="2" ry="2.9" fill={INK} stroke="none" />
        <circle cx="43.2" cy="32.5" r="0.8" fill="#fff" stroke="none" />
      {/if}
      <ellipse cx="39.5" cy="39.5" rx="2.6" ry="1.6" fill="#e8536b" stroke="none" opacity="0.35" />
      {#if face === 'cry' || face === 'hurt'}
        <path stroke-width="1.6" d="M42.5 43C43.5 41.6 45.2 41.4 46.5 42" />
      {:else if face}
        <path fill={MOUTH} stroke-width="1.4" d="M41.5 40.5L47.3 39.5C47.5 44.5 42.5 46 41.5 40.5Z" />
      {:else}
        <path stroke-width="1.6" d="M43.5 41.5C44.5 42.4 45.8 42.4 47 41.6" />
      {/if}

      <g fill={hair}>
        {#if look.hair === 'short'}
          <path d="M49 27C45 25 42 23 40 20C37 24 34 26 31 27C29 27 27 28 26 30C24 34 24 38 21 42C14 38 12 30 14 24C17 13 25 10 33 10C42 10 49 16 49 27Z" />
        {:else if look.hair === 'spiky'}
          <path d="M49 27L55 21L48 19L51 10L42 12L38 4L31 10L22 5L20 13L10 13L13 21L6 25L12 30L9 37L16 37L20 43C24 39 25 34 26 30L32 28L36 23L41 28L44 23Z" />
        {:else if look.hair === 'curly'}
          <path d="M48 28A5 5 0 0 0 53 20A7 7 0 0 0 44 11A8 8 0 0 0 29 8A7 7 0 0 0 16 14A7 7 0 0 0 10 26A6 6 0 0 0 11 37A5 5 0 0 0 20 43A5 5 0 0 0 26 36A5 5 0 0 0 31 29A5 5 0 0 0 40 27A5 5 0 0 0 48 28Z" />
        {:else if look.hair === 'bob'}
          <path d="M49 29C43 30 37 29 32 27C32 35 33 43 30 50H14C10 44 10 32 13 24C17 13 25 10 33 10C43 10 50 17 49 29Z" />
        {:else if look.hair === 'long'}
          <path d="M49 28C43 27 39 23 37 18C35 23 32 27 30 29C30 42 33 56 29 67C22 70 13 69 8 66C5 55 11 42 12 28C15 14 24 10 33 10C43 10 50 17 49 28Z" />
        {:else if look.hair === 'ponytail'}
          <path d="M49 26C40 26 31 26 27 28C25 32 24 36 21 40C14 36 12 29 14 23C17 13 25 10 33 10C42 10 48 16 49 26Z" />
        {:else if look.hair === 'bun'}
          <path d="M49 27C44 21 36 21 30 26C27 30 25 36 21 40C14 36 12 29 14 23C17 14 25 11 33 11C42 11 48 17 49 27Z" />
        {/if}
      </g>
      {#if gesture?.over === 'head'}
        {@render bentArm(gesture.side[1])}
      {/if}
    {:else}
      {#if view === 'front'}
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
      {/if}

      {#if !isSitting}
        {@render leg(up[0])}
        <g transform="matrix(-1 0 0 1 64 0)">{@render leg(up[1])}</g>
      {/if}
      {#if !gesture}
        {@render arm(up[1])}
        <g transform="matrix(-1 0 0 1 64 0)">{@render arm(up[0])}</g>
      {:else if view === 'back'}
        {@render bentArms(gesture.back ?? gesture.front)}
      {:else if !gesture.over}
        {@render bentArms(gesture.front)}
      {/if}

      {#if look.outfit === 'dress'}
        <path fill={outfit} d="M22 48H42L43 58L47 69C41 72 23 72 17 69L21 58Z" />
        <path d="M21.5 59C28 61 36 61 42.5 59" />
      {:else}
        <path fill={sleeves} d="M22 48H42C44 56 44 63 43 70H21C20 63 20 56 22 48Z" />
      {/if}
      {#if look.outfit === 't_shirt'}
        <path fill={stripe} stroke="none" d="M22 57.5H42.6V62H21.4Z" />
      {:else if view === 'back'}
        {#if look.outfit === 'hoodie'}
          <path fill={outfit} d="M20 48C20 60 28 63 32 63S44 60 44 48Z" />
        {:else if look.outfit === 'jacket'}
          <path d="M21 66H43" />
        {:else if look.outfit === 'suit'}
          <path d="M32 62V70" />
        {:else if look.outfit === 'overalls'}
          <path fill={outfit} d="M20.6 61H43.4L43 70H21Z" />
          <path stroke={INK} stroke-width="4.5" d="M26 61L38 49M38 61L26 49" />
          <path stroke={outfit} stroke-width="2.5" d="M26 62L38 49M38 62L26 49" />
        {/if}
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
      <!-- From behind, the legs are hidden by the back of the seat. -->
      {#if isSitting && view === 'front'}
        {@render bentLeg()}
        <g transform="matrix(-1 0 0 1 64 0)">{@render bentLeg()}</g>
      {/if}
      {#if gesture?.over === 'body' && view === 'front'}
        {@render bentArms(gesture.front)}
      {/if}

      <g fill={skin}>
        <circle cx="15" cy="34" r="3.5" />
        <circle cx="49" cy="34" r="3.5" />
        <ellipse cx="32" cy="32" rx="17.5" ry="16.5" />
      </g>
      {#if view === 'front'}
        {#if face === 'laugh'}
          <path d="M22.5 36Q25.5 32 28.5 36M35.5 36Q38.5 32 41.5 36" />
        {:else if face === 'cry'}
          <path d="M22.5 34.5Q25.5 37.5 28.5 34.5M35.5 34.5Q38.5 37.5 41.5 34.5" />
        {:else if face === 'hurt'}
          <path d="M23 33L28 37M28 33L23 37M36 33L41 37M41 33L36 37" />
        {:else}
          <g fill={INK} stroke="none">
            <ellipse cx="25.5" cy="35" rx="2.1" ry="2.9" />
            <ellipse cx="38.5" cy="35" rx="2.1" ry="2.9" />
          </g>
          <g fill="#fff" stroke="none">
            <circle cx="26.2" cy="34" r="0.8" />
            <circle cx="39.2" cy="34" r="0.8" />
          </g>
        {/if}
        <g fill="#e8536b" stroke="none" opacity="0.35">
          <ellipse cx="21.5" cy="40" rx="2.6" ry="1.6" />
          <ellipse cx="42.5" cy="40" rx="2.6" ry="1.6" />
        </g>
        {#if face === 'cry' || face === 'hurt'}
          <path stroke-width="1.6" d="M29 43.5C30.5 41.5 33.5 41.5 35 43.5" />
        {:else if face}
          <path fill={MOUTH} stroke-width="1.4" d="M27.5 40H36.5C36.5 45.5 27.5 45.5 27.5 40Z" />
        {:else}
          <path stroke-width="1.6" d="M29.5 41C31 42.6 33 42.6 34.5 41" />
        {/if}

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
        {#if gesture?.over === 'head'}
          {@render bentArms(gesture.front)}
        {/if}
      {:else}
        <g fill={hair}>
          {#if look.hair === 'spiky'}
            <path d="M14 34L9 24L15 23L12 13L21 15L25 6L32 12L41 5L43 14L52 12L49 22L55 25L50 34L49 42L43 40L38 47L32 42L26 47L21 40L15 42Z" />
          {:else if look.hair === 'curly'}
            <path d="M14 38A5 5 0 0 1 10 28A6 6 0 0 1 13 18A7 7 0 0 1 24 11A8 8 0 0 1 39 10A7 7 0 0 1 51 18A6 6 0 0 1 54 28A5 5 0 0 1 50 38A5 5 0 0 1 43 45A6 6 0 0 1 32 47A6 6 0 0 1 21 45A5 5 0 0 1 14 38Z" />
          {:else if look.hair === 'bob'}
            <path d="M12 34C10 17 20 10 32 10S54 17 52 34C52 41 54 47 51 51C44 53 20 53 13 51C10 47 12 41 12 34Z" />
          {:else if look.hair === 'long'}
            <path d="M12 32C10 17 20 10 32 10S54 17 52 32C52 46 57 58 53 67C46 70 18 70 11 67C7 58 12 46 12 32Z" />
          {:else if look.hair !== 'none'}
            <path d="M14 34C11 17 21 10 32 10S53 17 50 34C49 41 43 46 32 46S15 41 14 34Z" />
          {/if}
          {#if look.hair === 'ponytail'}
            <path d="M27 21C21 32 23 48 32 58C41 48 43 32 37 21C34 19 30 19 27 21Z" />
          {:else if look.hair === 'bun'}
            <circle cx="32" cy="12" r="7.5" />
          {/if}
        </g>
      {/if}
    {/if}
    {#if gesture}
      {@render marks(gesture)}
      <g transform="matrix(-1 0 0 1 64 0)">{@render marks(gesture)}</g>
    {/if}
  </g>
</svg>

<style>
  svg {
    display: block;
    width: 100%;
  }
</style>
