<script lang="ts">
  import { live } from './live.svelte'
  import SpeakingMarker from './SpeakingMarker.svelte'

  /** Everyone who the user is connected to and who has the camera on (VOC-6). */

  const { voice } = live
  const { compare } = new Intl.Collator('en')

  /** In the order of the people list, which does not change with every step. */
  let others = $derived(
    voice.connections
      .filter((other) => other.has_camera)
      .sort((a, b) => compare(a.username, b.username)),
  )
</script>

{#snippet tile(username: string, picture: MediaStream | undefined, isMe: boolean)}
  <li>
    <!-- The voice comes from somewhere else, so there is nothing to hear here. -->
    <!-- Without the tab index, Tab would stop at every video in Firefox. -->
    <video
      tabindex="-1"
      class={{ mirrored: isMe }}
      autoplay
      playsinline
      muted
      aria-label={isMe ? 'Your camera' : `Camera of ${username}`}
      {@attach (video) => {
        video.srcObject = picture ?? null
      }}
    ></video>
    <span>
      {#if voice.speaking.has(username)}<SpeakingMarker />{/if}
      <span class="name">{username}{isMe ? ' (you)' : ''}</span>
    </span>
  </li>
{/snippet}

{#if voice.camera || others.length}
  <!-- Safari only calls it a list with this role, because it has no bullets. -->
  <!-- A click on a tile must not take the focus from the map, or the keys would stop. -->
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <ul role="list" aria-label="Cameras" onmousedown={(event) => event.preventDefault()}>
    {#if voice.camera}{@render tile(live.username, voice.camera, true)}{/if}
    {#each others as { username, slot } (username)}
      {@render tile(username, voice.pictures[slot], false)}
    {/each}
  </ul>
{/if}

<style>
  ul {
    display: flex;
    flex-wrap: wrap;
    justify-content: center;
    gap: 0.5rem;
    position: absolute;
    inset: 0 0 auto;
    margin: 0;
    padding: 0.5rem;
    list-style: none;
    /* Between the tiles, clicks go to the map. */
    pointer-events: none;
  }

  li {
    position: relative;
    width: clamp(6rem, 12vw, 10rem);
    aspect-ratio: 16 / 9;
    border-radius: 0.5rem;
    overflow: hidden;
    background: #211c2b;
    pointer-events: auto;
  }

  video {
    display: block;
    width: 100%;
    height: 100%;
    object-fit: cover;
  }

  /* As people know themselves. Others see it the right way round. */
  .mirrored {
    transform: scaleX(-1);
  }

  li > span {
    display: flex;
    align-items: center;
    gap: 0.25rem;
    position: absolute;
    inset: auto auto 0 0;
    max-width: 100%;
    box-sizing: border-box;
    padding: 0.125rem 0.375rem;
    border-start-end-radius: 0.5rem;
    background: rgb(33 28 43 / 0.82);
    color: #fff;
    font-size: 0.75rem;
  }

  .name {
    min-width: 0;
    overflow-wrap: anywhere;
  }
</style>
