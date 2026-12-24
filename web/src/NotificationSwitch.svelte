<script lang="ts">
  import { isDesktop } from './elsewhere.svelte'
  import { keepFocus } from './focus'
  import { notifications } from './notifications.svelte'
  import { explainNotifications } from './permissions'

  /** Turns notifications on or off on this device (SET-1). */

  const id = $props.id()

  let field: HTMLElement
</script>

<!-- The user may come back from allowing them. -->
<svelte:window onfocus={() => notifications.refresh()} />

<div class="notifications" {@attach keepFocus(() => field)}>
  <label>
    <input
      type="checkbox"
      aria-describedby="{id}-hint"
      bind:checked={() => notifications.isOn, (isOn) => notifications.turn(isOn)}
      {@attach (element) => {
        field = element
      }}
    />
    Notifications
  </label>
  <p id="{id}-hint" class="hint">
    You get one for each new direct message, unless you are reading that chat. They make no sound
    while you are on Do not disturb. This is only for this device.
  </p>
  {#if notifications.canAsk}
    <button type="button" onclick={() => notifications.ask()}>
      Allow notifications in {isDesktop ? 'the system' : 'the browser'}
    </button>
  {/if}
  <p role="status">
    {#if notifications.isOn && notifications.permission === 'denied'}{explainNotifications()}{/if}
  </p>
</div>

<style>
  /* Like push to talk above */
  .notifications {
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

  button {
    justify-self: start;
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
</style>
