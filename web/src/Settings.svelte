<script lang="ts">
  import DeviceTests from './DeviceTests.svelte'
  import NotificationSwitch from './NotificationSwitch.svelte'
  import PushToTalk from './PushToTalk.svelte'
  import ThemeChoice from './ThemeChoice.svelte'

  /** What the user can change about the app. Every change applies at once (SET-1). */
  let { onclose }: { onclose: () => void } = $props()

  let dialog: HTMLDialogElement

  /** The browser then keeps the focus inside, and gives it back at the end. */
  function open(element: HTMLDialogElement) {
    dialog = element
    dialog.showModal()
  }
</script>

<dialog aria-labelledby="settings-title" {onclose} {@attach open}>
  <h2 id="settings-title">Settings</h2>
  <ThemeChoice />
  <DeviceTests />
  <PushToTalk />
  <NotificationSwitch />
  <div class="buttons">
    <button onclick={() => dialog.close()}>Close</button>
  </div>
</dialog>

<style>
  dialog {
    width: 30rem;
    max-width: calc(100vw - 2rem);
    box-sizing: border-box;
  }

  h2 {
    margin-top: 0;
  }
</style>
