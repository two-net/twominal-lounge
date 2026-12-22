<script lang="ts">
  import DeviceTests from './DeviceTests.svelte'
  import { live } from './live.svelte'

  /** The last step before the first visit from this device (VOC-9). */

  /** What was here before is gone, so tell screen readers about this. */
  function focus(heading: HTMLElement) {
    heading.focus()
  }
</script>

<h2 tabindex="-1" {@attach focus}>Check your microphone, speaker and camera</h2>
<p>
  Make sure that others will hear and see you, or enter without a test. You arrive with the
  microphone muted and the camera off. All of this is in the settings later too.
</p>
<DeviceTests />
<div class="buttons">
  <button onclick={() => live.finishDeviceCheck()}>Enter the lounge</button>
</div>

<style>
  h2:focus {
    outline: none;
  }

  .buttons {
    margin-bottom: 2rem;
  }
</style>
