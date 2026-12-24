<script lang="ts">
  import { onDestroy } from 'svelte'
  import { chime } from './chime'
  import { devices, refresh, type Opened } from './devices.svelte'
  import { live } from './live.svelte'
  import { MicrophoneLevel, SPEECH_LEVEL } from './speaking'

  /**
   * Chooses and tests the microphone, the speaker and the camera (VOC-9). Each choice
   * applies at once, also to a conversation that is going on.
   */

  const { microphone, speaker, camera } = devices
  const { voice } = live

  const id = $props.id()

  /** What a test is doing, and what the user should know about it. */
  let microphoneTest = $state.raw<{ release: () => void; track?: MediaStreamTrack }>()
  let microphoneProblem = $state('')
  /** Whether the microphone has picked up anything since the test began. */
  let hasHeard = $state(false)
  let cameraTest = $state.raw<{ release: () => void; picture?: MediaStream }>()
  let cameraProblem = $state('')
  let speakerNews = $state('')
  let isPlaying = false

  // The user may have allowed something on an earlier visit.
  refresh()

  onDestroy(() => {
    microphoneTest?.release()
    cameraTest?.release()
  })

  function toggleMicrophone() {
    microphoneProblem = ''
    if (microphoneTest) {
      microphoneTest.release()
      microphoneTest = undefined
      return
    }
    const release = microphone.use(({ track, problem }: Opened) => {
      hasHeard = false
      microphoneTest = track && { release, track }
      microphoneProblem = problem ?? ''
    })
    microphoneTest = { release }
  }

  function toggleCamera() {
    cameraProblem = ''
    if (cameraTest) {
      cameraTest.release()
      cameraTest = undefined
      return
    }
    const release = camera.use(({ track, problem }: Opened) => {
      cameraTest = track && { release, picture: new MediaStream([track]) }
      cameraProblem = problem ?? ''
    })
    cameraTest = { release }
  }

  async function playSound() {
    if (isPlaying) return
    isPlaying = true
    speakerNews = 'Playing a sound…'
    try {
      await chime()
      speakerNews = 'Did you hear three notes? If not, turn up the volume or choose another speaker.'
    } catch {
      speakerNews = 'The sound does not play on this speaker. Choose another one.'
    }
    isPlaying = false
  }

  /** Shows how loud a microphone is for as long as the meter is on the page. */
  function show(track: MediaStreamTrack) {
    return (meter: HTMLMeterElement) => {
      const level = new MicrophoneLevel(track)
      let request = requestAnimationFrame(function frame() {
        request = requestAnimationFrame(frame)
        const loudness = level.read()
        if (loudness > SPEECH_LEVEL) hasHeard = true
        // In decibels, as people hear it. It falls slowly, so that it does not flicker.
        const decibels = 20 * Math.log10(Math.max(loudness, 1e-6))
        meter.value = Math.max(1 + decibels / 60, meter.value - 0.02)
      })
      return () => {
        cancelAnimationFrame(request)
        level.close()
      }
    }
  }
</script>

{#snippet choice(device: typeof microphone | typeof speaker, label: string)}
  <label for="{id}-{device.name}">{label}</label>
  <select
    id="{id}-{device.name}"
    aria-describedby="{id}-{device.name}-hint"
    bind:value={() => device.choice?.id ?? '', (chosen) => device.choose(chosen)}
  >
    <option value="">System default</option>
    {#each device.connected as { id, label } (id)}
      <option value={id}>{label}</option>
    {/each}
    <!-- It stays the choice, and is used again as soon as it is back. -->
    {#if device.choice && !device.connected.some(({ id }) => id === device.choice!.id)}
      <option value={device.choice.id}>
        {device.choice.label}{device.isMissing ? ' (not connected)' : ''}
      </option>
    {/if}
  </select>
{/snippet}

<div class="tests">
  <div class="test">
    {@render choice(microphone, 'Microphone')}
    <button type="button" onclick={toggleMicrophone}>
      {microphoneTest ? 'Stop the microphone test' : 'Test microphone'}
    </button>
    {#if microphoneTest?.track}
      <meter
        min="0"
        max="1"
        aria-label="Microphone level"
        {@attach show(microphoneTest.track)}
      ></meter>
    {/if}
    <p id="{id}-microphone-hint" class="hint">
      {voice.isMuted
        ? 'Nobody else hears the test.'
        : 'Your microphone is on, so people near you hear you now.'}
      {#if !microphone.connected.length}The test also lets you choose another one.{/if}
    </p>
    <p role="status">
      {#if microphoneProblem}
        {microphoneProblem}
      {:else if microphoneTest?.track}
        {hasHeard ? 'Your microphone works.' : 'Say something. The bar moves when you are heard.'}
      {:else if microphoneTest}
        Allow the microphone if the browser asks.
      {/if}
    </p>
  </div>

  <div class="test">
    {@render choice(speaker, 'Speaker')}
    <button type="button" onclick={playSound}>Play a test sound</button>
    <p id="{id}-speaker-hint" class="hint">
      {#if speaker.connected.length}
        You hear everyone through this.
      {:else if microphone.connected.length}
        This browser does not list your speakers. You can choose one in the settings of your system.
      {:else}
        Browsers only list your speakers once you allow the microphone. Test it to choose another
        one.
      {/if}
    </p>
    <p role="status">{speakerNews}</p>
  </div>

  <div class="test">
    {@render choice(camera, 'Camera')}
    <button type="button" onclick={toggleCamera}>
      {cameraTest ? 'Stop the camera test' : 'Test camera'}
    </button>
    {#if cameraTest?.picture}
      <!-- Without the tab index, Tab would stop at every video in Firefox. -->
      <video
        tabindex="-1"
        autoplay
        playsinline
        muted
        aria-label="Your camera"
        {@attach (video) => {
          video.srcObject = cameraTest?.picture ?? null
        }}
      ></video>
    {/if}
    <p id="{id}-camera-hint" class="hint">
      {voice.camera
        ? 'Your camera is on, so people near you see you now.'
        : 'Nobody else sees the test.'}
      {#if !camera.connected.length}The test also lets you choose another one.{/if}
    </p>
    <p role="status">
      {#if cameraProblem}
        {cameraProblem}
      {:else if cameraTest?.picture}
        Your camera works if you see yourself here.
      {:else if cameraTest}
        Allow the camera if the browser asks.
      {/if}
    </p>
  </div>
</div>

<style>
  .tests {
    display: grid;
    gap: 1.5rem;
    max-width: 26rem;
    margin: 1.5rem auto;
    text-align: start;
  }

  .test {
    display: grid;
    gap: 0.5rem;
  }

  label {
    font-weight: bold;
  }

  select {
    font: inherit;
    /* Names can be long, and would make the page wider. */
    width: 100%;
    min-width: 0;
    padding: 0.5rem;
  }

  button {
    justify-self: start;
  }

  meter {
    width: 100%;
    height: 1.25rem;
  }

  /* As people know themselves. Others see it the right way round. */
  video {
    width: 100%;
    aspect-ratio: 16 / 9;
    border-radius: 0.5rem;
    background: #211c2b;
    object-fit: cover;
    transform: scaleX(-1);
  }

  p {
    margin: 0;
  }

  .hint {
    font-size: 0.875rem;
  }

  [role='status'] {
    font-weight: bold;
  }

  /* Still there for screen readers, which only notice a change to what they know. */
  [role='status']:empty {
    margin-top: -0.5rem;
  }
</style>
