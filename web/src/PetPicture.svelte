<script lang="ts">
  import type { PetKind } from './appearance'
  import type { PetMood } from './pets'

  /** A pet. Whatever is around it has to say what it is. */
  let { kind, view = 'front', stride = 0, mood = 'awake', hasShadow = true }: {
    kind: PetKind
    /** From the side, the pet looks to the right. It always sleeps the same way. */
    view?: 'front' | 'back' | 'side'
    /** Which legs are ahead or up while walking. */
    stride?: -1 | 0 | 1
    mood?: PetMood
    /** The map draws the shadow itself, because the pet can be above it. */
    hasShadow?: boolean
  } = $props()

  const INK = '#2e2636'
  const PINK = '#f3a6b4'
  const BEAK = '#f0893e'

  const coats: Record<PetKind, string> = {
    cat: '#98a0b8',
    dog: '#dda15e',
    rabbit: '#f7f0e6',
    fox: '#ea7a34',
    hedgehog: '#f3dcbc',
    duck: '#f8d354',
  }

  let coat = $derived(coats[kind])
  let isBack = $derived(view === 'back')
  /** How far the leg on the left of the picture is up, and then the other one. */
  let up = $derived([stride === 1 ? 3.5 : 0, stride === -1 ? 3.5 : 0] as const)

  /** From the side, most of them are the same shape. */
  const BODY =
    'M12 45C11 37 18 35 28 35H42C48 36 50 42 48 47C47 51 43 52 38 52H20C15 52 12 50 12 45Z'

  /** The foot of a duck from the side */
  const foot = (x: number) => `M${x} 50V54.5C${x + 5} 54.5 ${x + 8} 57 ${x + 8} 59H${x - 2}V50Z`

  /** From the side: a leg whose foot is this far in front of where it begins. */
  const leg = (x: number, ahead: number) =>
    `M${x} 48L${x + ahead} ${55.5 - Math.abs(ahead) / 3}`
</script>

{#snippet eye(x: number, y: number)}
  {#if mood === 'happy'}
    <path d="M{x - 2.8} {y + 1.2}Q{x} {y - 3.4} {x + 2.8} {y + 1.2}" />
  {:else if mood === 'asleep'}
    <path d="M{x - 2.8} {y}Q{x} {y + 3.2} {x + 2.8} {y}" />
  {:else}
    <ellipse cx={x} cy={y} rx="2" ry="2.6" fill={INK} stroke="none" />
    <circle cx={x + 0.7} cy={y - 0.9} r="0.7" fill="#fff" stroke="none" />
  {/if}
{/snippet}

{#snippet eyes(x: number, y: number)}
  {@render eye(32 - x, y)}
  {@render eye(32 + x, y)}
{/snippet}

{#snippet muzzle(y: number)}
  <path fill={INK} stroke-width="1" d="M30.4 {y}H33.6L32 {y + 1.8}Z" />
  <path stroke-width="1.5" d="M28.5 {y + 3.6}C29.5 {y + 5} 31.5 {y + 5} 32 {y + 2.5}C32.5 {y + 5} 34.5 {y + 5} 35.5 {y + 3.6}" />
{/snippet}

{#snippet cheeks(x: number, y: number, color: string, opacity: number)}
  <g fill={color} stroke="none" {opacity}>
    <ellipse cx={32 - x} cy={y} rx="2.7" ry="1.75" />
    <ellipse cx={32 + x} cy={y} rx="2.7" ry="1.75" />
  </g>
{/snippet}

<!-- From the front and from behind -->
{#snippet paws(x: number)}
  <g fill={coat}>
    <ellipse cx={32 - x} cy={56 - up[0]} rx="4.6" ry="3" />
    <ellipse cx={32 + x} cy={56 - up[1]} rx="4.6" ry="3" />
  </g>
{/snippet}

{#snippet line(path: string)}
  <path d={path} stroke={INK} stroke-width="8.5" />
  <path d={path} stroke={coat} stroke-width="4.5" />
{/snippet}

<!-- The two legs on one side, which go to where the ones on the other side come from. -->
{#snippet legs(back: number, front: number, ahead: number)}
  {@render line(leg(back, ahead))}
  {@render line(leg(front, -ahead))}
{/snippet}

<!-- A body on four legs. The line around it is open where the legs on this side begin. -->
{#snippet standing(body: string)}
  {@render legs(21, 41, -5 * stride)}
  <path fill={coat} d={body} />
  {@render legs(18, 38, 5 * stride)}
  <path fill={coat} stroke="none" d="M15.5 42H43V49.5H15.5Z" />
{/snippet}

<!-- The body of a pet that lies on the floor -->
{#snippet lying()}
  <path fill={coat} d="M6 51C6 42 16 36 32 36S58 42 58 51C58 57 50 59.5 32 59.5S6 57 6 51Z" />
{/snippet}

{#snippet catHead()}
  <g fill={coat}>
    <path d="M15 25L14 7L25 14ZM49 25L50 7L39 14Z" />
    <ellipse cx="32" cy="27" rx="18" ry="15" />
  </g>
  <path d="M32 13V18M27 14V17M37 14V17" />
  {#if !isBack}
    <path stroke-width="1.4" d="M8 28L16 30M8 35L16 33.5M56 28L48 30M56 35L48 33.5" />
    {@render eyes(8, 27)}
    {@render muzzle(31)}
  {/if}
{/snippet}

{#snippet dogHead()}
  <path fill={coat} d="M32 10C44 10 48 18 48 27S42 43 32 43S16 36 16 27S20 10 32 10Z" />
  <g fill="#8a5a33">
    <path d="M20 13C11 11 7 22 9 33C12 38 17 35 18 29C18 23 21 19 20 13Z" />
    <path d="M44 13C53 11 57 22 55 33C52 38 47 35 46 29C46 23 43 19 44 13Z" />
  </g>
  {#if !isBack}
    <path fill="#fff" stroke="none" d="M32 28C38 28 41 32 40 36C39 41 25 41 24 36C23 32 26 28 32 28Z" />
    {#if mood !== 'asleep'}
      <path fill="#f07a86" stroke-width="1.5" d="M29.8 36H34.2V39.5C34.2 42.5 29.8 42.5 29.8 39.5Z" />
    {/if}
    {@render eyes(8, 25)}
    <ellipse cx="32" cy="30.5" rx="3" ry="2.2" fill={INK} stroke="none" />
    <path stroke-width="1.5" d="M27 35C29 37 31 36.5 32 34.5C33 36.5 35 37 37 35" />
  {/if}
{/snippet}

{#snippet rabbitHead()}
  <g fill={coat}>
    <path d="M27 22C19 20 17 8 21 3C27 4 31 13 30 22ZM37 22C45 20 47 8 43 3C37 4 33 13 34 22Z" />
    <ellipse cx="32" cy="32" rx="16" ry="13.5" />
  </g>
  {#if !isBack}
    <path stroke={PINK} stroke-width="3" d="M23 8C23 13 25 16 27 18M41 8C41 13 39 16 37 18" />
    {@render cheeks(10.5, 36.5, PINK, 0.6)}
    {@render eyes(7.5, 31)}
    {@render muzzle(35)}
    <path fill="#fff" stroke-width="1.2" d="M30.2 40H33.8V43H30.2Z" />
  {/if}
{/snippet}

{#snippet foxHead()}
  <g fill={coat}>
    <path d="M14 26L11 5L27 14ZM50 26L53 5L37 14Z" />
    <path d="M32 12C45 12 52 21 52 28C46 32 40 43 32 43S18 32 12 28C12 21 19 12 32 12Z" />
  </g>
  <path fill={INK} stroke="none" d="M13.6 14L11 5L18.5 9.2ZM50.4 14L53 5L45.5 9.2Z" />
  {#if !isBack}
    <path fill="#fff" stroke="none" d="M13.4 28.2C20 26 28 28 32 35C36 28 44 26 50.6 28.2C45 32 39.5 42 32 42S19 32 13.4 28.2Z" />
    {@render eyes(8.5, 27)}
    <ellipse cx="32" cy="36.5" rx="2.6" ry="2" fill={INK} stroke="none" />
  {/if}
{/snippet}

{#snippet hedgehogSpikes()}
  <path
    fill="#7a5540"
    d="M12 56L5 50L10 46L4 39L10 36L6 28L13 27L12 18L19 19L21 10L27 14L32 7L37 14L43 10L45 19L52 18L51 27L58 28L54 36L60 39L54 46L59 50L52 56Z"
  />
{/snippet}

{#snippet hedgehogFace()}
  <g fill={coat}>
    <circle cx="18" cy="27" r="4" />
    <circle cx="46" cy="27" r="4" />
    <path d="M32 24C36 20 48 25 48 38C48 50 42 57 32 57S16 50 16 38C16 25 28 20 32 24Z" />
  </g>
  {@render cheeks(10.5, 43, '#e8536b', 0.35)}
  {@render eyes(7.5, 37)}
  <ellipse cx="32" cy="41.5" rx="3" ry="2.4" fill={INK} stroke="none" />
  <path stroke-width="1.5" d="M29 47C30.5 48.6 33.5 48.6 35 47" />
{/snippet}

{#snippet duckBody()}
  <g fill={coat}>
    <path d="M17 44C17 36 24 33 32 33S47 36 47 44C47 53 42 57 32 57S17 53 17 44Z" />
    <path d="M18 40C11 41 9 47 12 52C17 52 20 49 20 45ZM46 40C53 41 55 47 52 52C47 52 44 49 44 45Z" />
  </g>
{/snippet}

{#snippet duckHead()}
  <g fill={coat}>
    <path d="M30 9C28 4 33 2 35 4C34 5 35 7 36 9Z" />
    <circle cx="32" cy="23" r="15" />
  </g>
  {#if !isBack}
    {@render eyes(8, 21)}
    <path fill={BEAK} d="M24 27C27 24 37 24 40 27C40 32 36 33 32 33S24 32 24 27Z" />
    <path stroke-width="1.5" d="M24.5 28C29 30 35 30 39.5 28" />
  {/if}
{/snippet}

<svg viewBox="0 0 64 64" aria-hidden="true">
  {#if hasShadow}
    <ellipse cx="32" cy="59" rx="18" ry="3.5" fill="#000" opacity="0.18" />
  {/if}
  <g fill="none" stroke={INK} stroke-width="2" stroke-linejoin="round" stroke-linecap="round">
    {#if mood === 'asleep'}
      {#if kind === 'cat'}
        {@render lying()}
        <g transform="translate(-3 15)">{@render catHead()}</g>
        <path fill={coat} d="M57 48C61 55 54 61 44 60C37 60 34 58 36 55.5C42 55 48 55 50 50Z" />
      {:else if kind === 'dog'}
        <path fill={coat} d="M52 46C60 46 63 40 61 34C55 34 53 39 48 42Z" />
        {@render lying()}
        <g transform="translate(-3 16)">{@render dogHead()}</g>
      {:else if kind === 'rabbit'}
        <circle cx="56" cy="50" r="5" fill={coat} />
        {@render lying()}
        <g transform="translate(-3 13)">{@render rabbitHead()}</g>
      {:else if kind === 'fox'}
        {@render lying()}
        <g transform="translate(-3 14)">{@render foxHead()}</g>
        <path fill={coat} d="M57 45C65 53 58 62 44 61C35 61 29 59 27 55.5C36 52 46 56 50 48Z" />
        <path fill="#fff" d="M38 60.6C33 60 28.5 58.4 27 55.5C31 54 35 53.7 39 54Z" />
      {:else if kind === 'hedgehog'}
        <g transform="translate(0 9.5) scale(1 0.85)">
          {@render hedgehogSpikes()}
          {@render hedgehogFace()}
        </g>
      {:else}
        <g transform="translate(0 2.5)">{@render duckBody()}</g>
        <g transform="translate(0 13)">{@render duckHead()}</g>
      {/if}
    {:else if view === 'side'}
      {#if kind === 'cat'}
        <path fill={coat} d="M15 46C4 46 1 32 7 26C10 23 14 26 11 30C8 35 12 39 20 39Z" />
        {@render standing(BODY)}
        <g fill={coat}>
          <path d="M33 20L33 4L44 12ZM47 12L56 4L57 20Z" />
          <ellipse cx="44.5" cy="25.5" rx="15.5" ry="13.5" />
        </g>
        <path d="M46 12V17M41 13V16M51 13V16" />
        <path stroke-width="1.4" d="M41 29L33 28M41.5 32.5L34 34.5" />
        {@render eye(51, 25)}
        <path fill={INK} stroke-width="1" d="M57 28.6H60L59.4 30.8Z" />
        <path stroke-width="1.5" d="M58.6 31C58 34 54.5 34.4 53 32.4" />
      {:else if kind === 'dog'}
        <path fill={coat} d="M16 42C7 42 3 34 5 28C11 28 14 34 20 37Z" />
        {@render standing(BODY)}
        <path fill={coat} d="M42 9C52 9 56 16 56.5 24C62 25 63.5 29 62.5 33C61 39 50 41 42 41C32 41 27 34 27 25S32 9 42 9Z" />
        <path fill="#fff" stroke="none" d="M56 25.4C61 26.2 62.3 29.4 61.5 32.6C60.3 37 54 39 48.5 39.6C46 35 49 25.6 56 25.4Z" />
        {#if mood === 'happy'}
          <path fill="#f07a86" stroke-width="1.5" d="M53 36.4L57.4 35.6V39.6C57.4 42.6 53 42.8 53 39.8Z" />
        {/if}
        <path stroke-width="1.5" d="M50.5 35.5C54 37.6 58 36.6 60.5 33.6" />
        <ellipse cx="61" cy="27.6" rx="2.6" ry="2.2" fill={INK} stroke="none" />
        {@render eye(49.5, 23)}
        <path fill="#8a5a33" d="M38 12C28 10 24 21 27 33C30 38 36 35 37.5 29C38 23 41 18 38 12Z" />
      {:else if kind === 'rabbit'}
        <circle cx="12" cy="46" r="5" fill={coat} />
        {@render standing('M12 45C11 36 20 33 31 35S48 41 47 47S40 52 30 52S13 52 12 45Z')}
        <g fill={coat}>
          <path d="M39 22C29 18 25 7 28 2C35 2 42 11 43 21Z" />
          <path d="M44 21C40 12 42 3 47 1C52 5 52 14 50 22Z" />
          <ellipse cx="44" cy="31" rx="14.5" ry="13" />
        </g>
        <path stroke={PINK} stroke-width="3" d="M46.5 7C45.5 11 46 15 47 18" />
        <ellipse cx="46" cy="36" rx="2.7" ry="1.75" fill={PINK} stroke="none" opacity="0.6" />
        {@render eye(50.5, 30)}
        <path fill={INK} stroke-width="1" d="M56 33H58.8L58 35Z" />
        <path stroke-width="1.5" d="M57 35.4C56.4 38 53.4 38.2 52 36.6" />
      {:else if kind === 'fox'}
        <path fill={coat} d="M18 47C5 51 -2 38 4 26C13 28 17 34 23 39Z" />
        <path fill="#fff" d="M4 26C1 32 .6 37 2.2 41.4C7 41 11 37.4 12.6 31C10 28.4 7 26.8 4 26Z" />
        {@render standing(BODY)}
        <g fill={coat}>
          <path d="M31 21L29 3L42 12ZM45 12L54 3L55 21Z" />
          <path d="M41 11C51 11 55 18 56 24L63 31C59 37 50 40 42 40C32 40 26 34 26.5 26C27 17 33 11 41 11Z" />
        </g>
        <path fill={INK} stroke="none" d="M30 12L29 3L36 7.8ZM54.4 12L54 3L49.2 7.8Z" />
        <path fill="#fff" stroke="none" d="M61.6 31C57 28.4 50 29 45.5 33C42.6 35.6 41.6 37.4 41.8 39C50 39.2 57.6 36.2 61.6 31Z" />
        <ellipse cx="61.6" cy="30.4" rx="2.3" ry="2" fill={INK} stroke="none" />
        {@render eye(51, 24.5)}
      {:else if kind === 'hedgehog'}
        <!-- Only the feet show below the spikes. -->
        {@render legs(25, 45, -5 * stride)}
        {@render legs(20, 40, 5 * stride)}
        <path
          fill="#7a5540"
          d="M11 53L4 49L9 44L2 38L9 35L5 26L13 26L12 16L20 18L23 9L29 14L36 7L39 15L46 12L47 21L52 24L46 53Z"
        />
        <path fill={coat} d="M38 30C44 22 53 28 55 37L62.5 42C62 46.5 57 48.5 53 49.5C50 53.5 45 54.5 38 54.5H17C30 53 35 42 38 30Z" />
        <circle cx="40" cy="28" r="4" fill={coat} />
        <ellipse cx="46" cy="42.5" rx="2.7" ry="1.75" fill="#e8536b" stroke="none" opacity="0.35" />
        {@render eye(50, 36.5)}
        <ellipse cx="61.4" cy="41.4" rx="2.5" ry="2.2" fill={INK} stroke="none" />
        <path stroke-width="1.5" d="M57.5 46.4C55.6 47.4 53.4 47 52.4 45.6" />
      {:else}
        <g fill={BEAK}>
          <path d={foot(24 - 6 * stride)} />
          <path d={foot(29 + 6 * stride)} />
        </g>
        <g fill={coat}>
          <path d="M6 33C11 36 16 36 21 35.5C28 32 43 32 48 38C52 47 43 54 30 54C16 54 7 45 6 33Z" />
          <path d="M18 41C24 37 35 38 38 42C36 49 25 51 18 41Z" />
          <path d="M37 9C34 4 39 1 42 3C41 5 42 7 44 9Z" />
          <circle cx="40" cy="23" r="15" />
        </g>
        {@render eye(47, 20)}
        <path fill={BEAK} d="M52.5 22C57 20.4 63 23 63 26C62.4 30 56 31 51.5 29.6C50.4 27 50.8 23.6 52.5 22Z" />
        <path stroke-width="1.5" d="M54 26.4C57 27 60 26.8 62 26" />
      {/if}
    {:else if kind === 'cat'}
      {#if !isBack}
        <path fill={coat} d="M43 54C56 56 58 44 52 38C50 36 47 39 49 41C52 46 48 49 42 47Z" />
      {/if}
      <path fill={coat} d="M20 58C17 46 24 38 32 38S47 46 44 58Z" />
      {#if !isBack}
        <path fill="#fff" stroke="none" d="M26 57C26 50 28 46 32 46S38 50 38 57Z" />
      {/if}
      {@render paws(7)}
      {@render catHead()}
      {#if isBack}
        <path fill={coat} d="M30 55C27 47 34 44 33 36C32 31 38 31 38 36C39 44 34 48 36 55Z" />
      {/if}
    {:else if kind === 'dog'}
      {#if !isBack}
        <path fill={coat} d="M43 52C52 52 56 45 54 38C48 38 46 44 42 46Z" />
      {/if}
      <path fill={coat} d="M20 58C17 46 24 38 32 38S47 46 44 58Z" />
      {@render paws(7)}
      {@render dogHead()}
      {#if isBack}
        <path fill={coat} d="M29 53C27 45 28 39 32 35C36 39 37 45 35 53Z" />
      {/if}
    {:else if kind === 'rabbit'}
      {#if !isBack}
        <circle cx="46" cy="52" r="5" fill={coat} />
      {/if}
      <path fill={coat} d="M20 58C17 47 24 41 32 41S47 47 44 58Z" />
      {@render paws(7)}
      {@render rabbitHead()}
      {#if isBack}
        <circle cx="32" cy="51" r="5.5" fill={coat} />
      {/if}
    {:else if kind === 'fox'}
      {#if !isBack}
        <path fill={coat} d="M42 56C56 60 63 47 57 33C49 36 48 44 41 47Z" />
        <path fill="#fff" d="M57 33C53 35 51 38 49 41C53 43 56 43 59.4 42C59.4 39 58.6 36 57 33Z" />
      {/if}
      <path fill={coat} d="M20 58C17 46 24 39 32 39S47 46 44 58Z" />
      {#if !isBack}
        <path fill="#fff" stroke="none" d="M27 57C27 50 28 46 32 46S37 50 37 57Z" />
      {/if}
      {@render paws(7)}
      {@render foxHead()}
      {#if isBack}
        <path fill={coat} d="M32 57C21 53 21 40 32 30C43 40 43 53 32 57Z" />
        <path fill="#fff" d="M32 30C28 33.6 25.6 37 24.5 40.5C29 38.5 35 38.5 39.5 40.5C38.4 37 36 33.6 32 30Z" />
      {/if}
    {:else if kind === 'hedgehog'}
      {@render paws(10)}
      {@render hedgehogSpikes()}
      {#if isBack}
        <path d="M20 30L22 34M32 22L33 26M44 30L42 34M26 40L28 44M38 40L37 44M20 47L22 50M44 47L42 50" />
      {:else}
        {@render hedgehogFace()}
        <path stroke-width="1.6" d="M22 {57 - up[0]}V{53 - up[0]}M42 {57 - up[1]}V{53 - up[1]}" />
      {/if}
    {:else}
      <path fill={BEAK} d="M22 {59 - up[0]}C22 {55 - up[0]} 29 {55 - up[0]} 29 {59 - up[0]}Z" />
      <path fill={BEAK} d="M35 {59 - up[1]}C35 {55 - up[1]} 42 {55 - up[1]} 42 {59 - up[1]}Z" />
      {@render duckBody()}
      {@render duckHead()}
      {#if isBack}
        <path fill={coat} d="M25 50C27 43 37 43 39 50C37 47.6 34 48 32 50.6C30 48 27 47.6 25 50Z" />
      {/if}
    {/if}
  </g>
</svg>

<style>
  svg {
    display: block;
    width: 100%;
  }
</style>
