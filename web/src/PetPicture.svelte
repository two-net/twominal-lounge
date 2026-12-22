<script lang="ts">
  import type { PetKind } from './appearance'

  /** A pet from the front. Whatever is around it has to say what it is. */
  let { kind }: { kind: PetKind } = $props()

  const INK = '#2e2636'
</script>

{#snippet eyes(x: number, y: number)}
  <g fill={INK} stroke="none">
    <ellipse cx={32 - x} cy={y} rx="2" ry="2.6" />
    <ellipse cx={32 + x} cy={y} rx="2" ry="2.6" />
  </g>
  <g fill="#fff" stroke="none">
    <circle cx={32.7 - x} cy={y - 0.9} r="0.7" />
    <circle cx={32.7 + x} cy={y - 0.9} r="0.7" />
  </g>
{/snippet}

{#snippet muzzle(y: number)}
  <path fill={INK} stroke-width="1" d="M30.4 {y}H33.6L32 {y + 1.8}Z" />
  <path stroke-width="1.5" d="M28.5 {y + 3.6}C29.5 {y + 5} 31.5 {y + 5} 32 {y + 2.5}C32.5 {y + 5} 34.5 {y + 5} 35.5 {y + 3.6}" />
{/snippet}

<svg viewBox="0 0 64 64" aria-hidden="true">
  <ellipse cx="32" cy="59" rx="18" ry="3.5" fill="#000" opacity="0.18" />
  <g fill="none" stroke={INK} stroke-width="2" stroke-linejoin="round" stroke-linecap="round">
    {#if kind === 'cat'}
      <g fill="#98a0b8">
        <path d="M43 54C56 56 58 44 52 38C50 36 47 39 49 41C52 46 48 49 42 47Z" />
        <path d="M20 58C17 46 24 38 32 38S47 46 44 58Z" />
        <path d="M15 25L14 7L25 14ZM49 25L50 7L39 14Z" />
        <ellipse cx="32" cy="27" rx="18" ry="15" />
      </g>
      <path fill="#fff" stroke="none" d="M26 57C26 50 28 46 32 46S38 50 38 57Z" />
      <path d="M32 13V18M27 14V17M37 14V17" />
      <path stroke-width="1.4" d="M8 28L16 30M8 35L16 33.5M56 28L48 30M56 35L48 33.5" />
      {@render eyes(8, 27)}
      {@render muzzle(31)}
    {:else if kind === 'dog'}
      <g fill="#dda15e">
        <path d="M43 52C52 52 56 45 54 38C48 38 46 44 42 46Z" />
        <path d="M20 58C17 46 24 38 32 38S47 46 44 58Z" />
        <path d="M32 10C44 10 48 18 48 27S42 43 32 43S16 36 16 27S20 10 32 10Z" />
      </g>
      <g fill="#8a5a33">
        <path d="M20 13C11 11 7 22 9 33C12 38 17 35 18 29C18 23 21 19 20 13Z" />
        <path d="M44 13C53 11 57 22 55 33C52 38 47 35 46 29C46 23 43 19 44 13Z" />
      </g>
      <path fill="#fff" stroke="none" d="M32 28C38 28 41 32 40 36C39 41 25 41 24 36C23 32 26 28 32 28Z" />
      <path fill="#f07a86" stroke-width="1.5" d="M29.8 36H34.2V39.5C34.2 42.5 29.8 42.5 29.8 39.5Z" />
      {@render eyes(8, 25)}
      <ellipse cx="32" cy="30.5" rx="3" ry="2.2" fill={INK} stroke="none" />
      <path stroke-width="1.5" d="M27 35C29 37 31 36.5 32 34.5C33 36.5 35 37 37 35" />
    {:else if kind === 'rabbit'}
      <g fill="#f7f0e6">
        <circle cx="46" cy="52" r="5" />
        <path d="M20 58C17 47 24 41 32 41S47 47 44 58Z" />
        <path d="M27 22C19 20 17 8 21 3C27 4 31 13 30 22ZM37 22C45 20 47 8 43 3C37 4 33 13 34 22Z" />
        <ellipse cx="32" cy="32" rx="16" ry="13.5" />
      </g>
      <path stroke="#f3a6b4" stroke-width="3" d="M23 8C23 13 25 16 27 18M41 8C41 13 39 16 37 18" />
      <g fill="#f3a6b4" stroke="none" opacity="0.6">
        <ellipse cx="21.5" cy="36.5" rx="2.6" ry="1.7" />
        <ellipse cx="42.5" cy="36.5" rx="2.6" ry="1.7" />
      </g>
      {@render eyes(7.5, 31)}
      {@render muzzle(35)}
      <path fill="#fff" stroke-width="1.2" d="M30.2 40H33.8V43H30.2Z" />
    {:else if kind === 'fox'}
      <path fill="#ea7a34" d="M42 56C56 60 63 47 57 33C49 36 48 44 41 47Z" />
      <path fill="#fff" d="M57 33C53 35 51 38 49 41C53 43 56 43 59.4 42C59.4 39 58.6 36 57 33Z" />
      <g fill="#ea7a34">
        <path d="M20 58C17 46 24 39 32 39S47 46 44 58Z" />
        <path d="M14 26L11 5L27 14ZM50 26L53 5L37 14Z" />
        <path d="M32 12C45 12 52 21 52 28C46 32 40 43 32 43S18 32 12 28C12 21 19 12 32 12Z" />
      </g>
      <path fill={INK} stroke="none" d="M13.6 14L11 5L18.5 9.2ZM50.4 14L53 5L45.5 9.2Z" />
      <path fill="#fff" stroke="none" d="M13.4 28.2C20 26 28 28 32 35C36 28 44 26 50.6 28.2C45 32 39.5 42 32 42S19 32 13.4 28.2Z" />
      <path fill="#fff" stroke="none" d="M27 57C27 50 28 46 32 46S37 50 37 57Z" />
      {@render eyes(8.5, 27)}
      <ellipse cx="32" cy="36.5" rx="2.6" ry="2" fill={INK} stroke="none" />
    {:else if kind === 'hedgehog'}
      <path
        fill="#7a5540"
        d="M12 56L5 50L10 46L4 39L10 36L6 28L13 27L12 18L19 19L21 10L27 14L32 7L37 14L43 10L45 19L52 18L51 27L58 28L54 36L60 39L54 46L59 50L52 56Z"
      />
      <g fill="#f3dcbc">
        <circle cx="18" cy="27" r="4" />
        <circle cx="46" cy="27" r="4" />
        <path d="M32 24C36 20 48 25 48 38C48 50 42 57 32 57S16 50 16 38C16 25 28 20 32 24Z" />
      </g>
      <path stroke-width="1.6" d="M22 57V53M42 57V53" />
      <g fill="#e8536b" stroke="none" opacity="0.35">
        <ellipse cx="21.5" cy="43" rx="2.8" ry="1.8" />
        <ellipse cx="42.5" cy="43" rx="2.8" ry="1.8" />
      </g>
      {@render eyes(7.5, 37)}
      <ellipse cx="32" cy="41.5" rx="3" ry="2.4" fill={INK} stroke="none" />
      <path stroke-width="1.5" d="M29 47C30.5 48.6 33.5 48.6 35 47" />
    {:else}
      <path fill="#f0893e" d="M22 59C22 55 29 55 29 59ZM35 59C35 55 42 55 42 59Z" />
      <g fill="#f8d354">
        <path d="M17 44C17 36 24 33 32 33S47 36 47 44C47 53 42 57 32 57S17 53 17 44Z" />
        <path d="M30 9C28 4 33 2 35 4C34 5 35 7 36 9Z" />
        <circle cx="32" cy="23" r="15" />
        <path d="M18 40C11 41 9 47 12 52C17 52 20 49 20 45ZM46 40C53 41 55 47 52 52C47 52 44 49 44 45Z" />
      </g>
      {@render eyes(8, 21)}
      <path fill="#f0893e" d="M24 27C27 24 37 24 40 27C40 32 36 33 32 33S24 32 24 27Z" />
      <path stroke-width="1.5" d="M24.5 28C29 30 35 30 39.5 28" />
    {/if}
  </g>
</svg>

<style>
  svg {
    display: block;
    width: 100%;
  }
</style>
