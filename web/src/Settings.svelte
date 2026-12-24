<script lang="ts">
  import AccountChoice from './AccountChoice.svelte'
  import BlockedPeople from './BlockedPeople.svelte'
  import DeviceTests from './DeviceTests.svelte'
  import KeyChoices from './KeyChoices.svelte'
  import { appear, appMotion } from './motion.svelte'
  import News from './News.svelte'
  import NotificationSwitch from './NotificationSwitch.svelte'
  import PushToTalk from './PushToTalk.svelte'
  import { appTheme } from './theme.svelte'
  import VolumeSliders from './VolumeSliders.svelte'

  /** What the user can change about the app. Every change applies at once (SET-1). */
  let { onclose }: { onclose: () => void } = $props()

  let dialog: HTMLDialogElement

  /** The browser then keeps the focus inside, and gives it back at the end. */
  function open(element: HTMLDialogElement) {
    dialog = element
    dialog.showModal()
  }
</script>

<dialog aria-labelledby="settings-title" {onclose} {@attach open} in:appear={{ y: 12 }}>
  <h2 id="settings-title">Settings</h2>
  <AccountChoice
    legend="Theme"
    hint="System is dark or light whenever your device is."
    options={[
      { value: 'system', label: 'System' },
      { value: 'dark', label: 'Dark' },
      { value: 'light', label: 'Light' },
    ]}
    name="theme"
    address="/theme"
    current={appTheme.current}
    use={(theme) => appTheme.use(theme)}
  />
  <AccountChoice
    legend="Reduced motion"
    hint="When this is on, nothing flashes or keeps moving only for decoration, and panels do not slide. Avatars and pets still walk. System is on whenever your device asks for less motion."
    options={[
      { value: 'system', label: 'System' },
      { value: 'on', label: 'On' },
      { value: 'off', label: 'Off' },
    ]}
    name="reduced_motion"
    address="/reduced-motion"
    current={appMotion.current}
    use={(choice) => appMotion.use(choice)}
  />
  <DeviceTests />
  <VolumeSliders />
  <PushToTalk />
  <KeyChoices />
  <NotificationSwitch />
  <BlockedPeople />
  <div class="buttons">
    <button onclick={() => dialog.close()}>Close</button>
  </div>
  <News />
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
