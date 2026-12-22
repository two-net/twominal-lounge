<script lang="ts">
  /** Shows a new recovery code. Nothing can show it again after this. */
  let { code, onsaved }: { code: string; onsaved: () => void } = $props()

  let copied = $state('')

  async function copy() {
    try {
      await navigator.clipboard.writeText(code)
      copied = 'Copied.'
    } catch {
      copied = 'Cannot copy. Select the code, or write it down.'
    }
  }

  /** The form that was here before is gone, so tell screen readers about this. */
  function focus(heading: HTMLElement) {
    heading.focus()
  }
</script>

<!-- The browser asks first, because closing or reloading the page loses the code. -->
<svelte:window onbeforeunload={(event) => event.preventDefault()} />

<h2 tabindex="-1" {@attach focus}>Save your recovery code</h2>
<p><code>{code}</code></p>
<p>
  <button type="button" onclick={copy}>Copy</button>
  <span role="status">{copied}</span>
</p>
<p>
  If you forget your password, this code lets you set a new one. Keep it somewhere safe.
</p>
<p>
  <strong>
    The code is shown only now. Without the password or the code, nobody can recover your
    account.
  </strong>
</p>
<button type="button" onclick={onsaved}>I have saved it</button>

<style>
  h2:focus {
    outline: none;
  }

  code {
    font-size: 1.25rem;
    user-select: all;
  }
</style>
