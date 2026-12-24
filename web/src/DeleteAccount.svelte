<script lang="ts">
  import { live } from './live.svelte'
  import { appear } from './motion.svelte'
  import News from './News.svelte'
  import { post } from './post'

  /** Asks for the password, and then deletes the account. */
  let { ondeleted, onclose }: { ondeleted: () => void; onclose: () => void } = $props()

  let password = $state('')
  let isBusy = $state(false)
  /** Why it did not work. */
  let problem = $state('')

  /** The live connection notices when it worked. */
  async function submit(event: SubmitEvent) {
    event.preventDefault()
    if (isBusy) return
    isBusy = true
    problem = ''
    const result = await post('/delete-account', { password })
    problem = result.problem
    isBusy = false
    if (!problem) ondeleted()
  }

  /** The browser then keeps the focus inside, and gives it back at the end. */
  function open(dialog: HTMLDialogElement) {
    dialog.showModal()
  }
</script>

<dialog
  aria-labelledby="delete-title"
  aria-describedby="delete-warning"
  {onclose}
  {@attach open}
  in:appear={{ y: 12 }}
>
  <h2 id="delete-title">Delete your account</h2>
  <p id="delete-warning">
    This deletes your account and everything stored about you, on every device:
    your avatar, EXP, pets, messages, blocks and reports.
    <strong>You cannot get it back, not even with your recovery code.</strong>
  </p>
  <form onsubmit={submit}>
    <!-- Tells password managers which account this is about. -->
    <input name="username" autocomplete="username" value={live.username} readonly hidden />
    <label for="delete-password">Password</label>
    <input
      id="delete-password"
      name="password"
      type="password"
      autocomplete="current-password"
      required
      bind:value={password}
    />
    <p role="alert">{problem}</p>
    <div>
      <button aria-disabled={isBusy}>Delete account</button>
      <button type="button" onclick={(event) => event.currentTarget.closest('dialog')?.close()}>
        Cancel
      </button>
    </div>
  </form>
  <News />
</dialog>

<style>
  dialog {
    max-width: 24rem;
    text-align: start;
  }

  h2 {
    margin-top: 0;
  }

  form {
    display: grid;
    gap: 0.5rem;
  }

  input {
    font: inherit;
    padding: 0.5rem;
  }

  [role='alert'] {
    margin: 0;
    font-weight: bold;
  }
</style>
