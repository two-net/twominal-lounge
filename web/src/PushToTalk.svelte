<script lang="ts">
  import { isDesktop } from './elsewhere.svelte'
  import KeyElsewhere from './KeyElsewhere.svelte'
  import { appKeys } from './keys.svelte'
  import { live } from './live.svelte'
  import { post } from './post'
  import { Saver } from './saver.svelte'

  /** Turns push to talk on or off (PTT-1). */

  const { voice } = live

  const id = $props.id()

  const saver = new Saver<boolean>({
    current: () => voice.isPushToTalk,
    use: (isOn) => voice.setPushToTalk(isOn),
    send: (isOn) => post('/push-to-talk', { is_on: isOn }),
  })

  function change(isOn: boolean) {
    voice.setPushToTalk(isOn)
    saver.save()
  }
</script>

<div class="push-to-talk">
  <label>
    <input
      type="checkbox"
      aria-describedby="{id}-hint"
      bind:checked={() => voice.isPushToTalk, change}
    />
    Push to talk
  </label>
  <p id="{id}-hint" class="hint">
    When this is on, others hear you only while you hold {appKeys.label('push_to_talk_key')}. You
    can choose another key under Keys.
  </p>
  <p role="status">{saver.problem}</p>
  {#if isDesktop}<KeyElsewhere />{/if}
</div>

<style>
  /* Like the tests of the devices above */
  .push-to-talk {
    display: grid;
    gap: 0.5rem;
    max-width: 26rem;
    margin: 1.5rem auto;
    text-align: start;
  }

  label {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    justify-self: start;
    font-weight: bold;
  }

  input {
    margin: 0;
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
