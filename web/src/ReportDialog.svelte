<script lang="ts">
  import { lengthOf } from './chat.svelte'
  import { keepFocus } from './focus'
  import { appear } from './motion.svelte'
  import News from './News.svelte'
  import { post } from './post'
  import { MAX_NOTE, reasons, type Reason, type Reported } from './reports'

  /** Tells the admins about a person or a message (MOD-2). The person does not hear about it. */
  let { reported, onclose }: { reported: Reported; onclose: () => void } = $props()

  let reason = $state<Reason>()
  let note = $state('')
  let tooLong = $derived(lengthOf(note) - MAX_NOTE)
  let isBusy = $state(false)
  let isSent = $state(false)
  /** Why it did not work. */
  let problem = $state('')
  let dialog: HTMLDialogElement
  let closeButton: HTMLElement | undefined

  async function submit(event: SubmitEvent) {
    event.preventDefault()
    if (isBusy) return
    isBusy = true
    problem = ''
    const { username, message } = reported
    const about = message ? { about: 'message', id: message.id } : { about: 'person', username }
    const result = await post('/report', { ...about, reason, note })
    problem = result.problem
    isBusy = false
    isSent = !problem
  }

  /** The browser then keeps the focus inside, and gives it back at the end. */
  function open(element: HTMLDialogElement) {
    dialog = element
    dialog.showModal()
  }

  /** Browsers count some characters as two, so they cannot check this by themselves. */
  function check(field: HTMLTextAreaElement) {
    field.setCustomValidity(tooLong > 0 ? `A note has at most ${MAX_NOTE} characters.` : '')
  }
</script>

<dialog
  aria-labelledby="report-title"
  {onclose}
  {@attach open}
  {@attach keepFocus(() => closeButton)}
  in:appear={{ y: 12 }}
>
  <h2 id="report-title">
    {reported.message ? `Report a message of ${reported.username}` : `Report ${reported.username}`}
  </h2>
  {#if !isSent}
    {#if reported.message}
      <blockquote><bdi>{reported.message.text}</bdi></blockquote>
    {/if}
    <p>
      {reported.message ? 'The admins get a copy of this message.' : 'This goes to the admins.'}
      {reported.username} is not told.
    </p>
    <form onsubmit={submit}>
      <fieldset>
        <legend>What is wrong?</legend>
        {#each reasons as { value, label } (value)}
          <label>
            <input type="radio" name="reason" {value} required bind:group={reason} />
            {label}
          </label>
        {/each}
      </fieldset>
      <label for="report-note">Note (optional)</label>
      <textarea
        id="report-note"
        rows="3"
        dir="auto"
        autocomplete="off"
        aria-describedby="report-hint"
        bind:value={note}
        {@attach check}
      ></textarea>
      <p id="report-hint" class="hint" role="status">
        {#if tooLong > 0}
          This is {tooLong} {tooLong === 1 ? 'character' : 'characters'} too long.
        {:else}
          Tell the admins what else they should know.
        {/if}
      </p>
      <p role="alert">{problem}</p>
      <div class="buttons">
        <button aria-disabled={isBusy}>Send report</button>
        <button type="button" onclick={() => dialog.close()}>Cancel</button>
      </div>
    </form>
  {/if}
  <p class="sent" role="status">
    {isSent ? `Your report about ${reported.username} was sent to the admins.` : ''}
  </p>
  {#if isSent}
    <div class="buttons">
      <button
        onclick={() => dialog.close()}
        {@attach (element) => {
          closeButton = element
        }}
      >
        Close
      </button>
    </div>
  {/if}
  <News />
</dialog>

<style>
  dialog {
    width: 28rem;
    max-width: calc(100vw - 2rem);
    box-sizing: border-box;
    scroll-padding-bottom: 5rem;
    text-align: start;
    overflow-wrap: anywhere;
  }

  h2 {
    margin-top: 0;
  }

  /* Still enough to know which one it is */
  blockquote {
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 5;
    line-clamp: 5;
    margin: 0 0 1rem;
    padding-inline-start: 0.75rem;
    border-inline-start: 3px solid GrayText;
    overflow: hidden;
    white-space: pre-wrap;
  }

  form {
    display: grid;
    gap: 0.5rem;
  }

  fieldset {
    margin-bottom: 0.5rem;
  }

  textarea {
    box-sizing: border-box;
    width: 100%;
    padding: 0.5rem;
    font: inherit;
    resize: vertical;
  }

  form p {
    margin: 0;
  }

  .hint {
    font-size: 0.875rem;
  }

  .sent,
  [role='alert'] {
    font-weight: bold;
  }

  /* Still there for screen readers, which only notice a change to what they know. */
  .sent:empty {
    margin: 0;
  }
</style>
