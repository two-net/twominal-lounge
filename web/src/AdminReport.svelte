<script lang="ts">
  import { tick, untrack } from 'svelte'
  import { MAX_OUTCOME, type Case } from './admin'
  import { lengthOf } from './chat.svelte'
  import { post } from './post'
  import { reasons } from './reports'
  import { describeTime } from './time'

  /** One report, and what an admin can do about it (MOD-4). Everything in it is only ever text. */
  let { report, onmoderate, onclose, ondelete }: {
    report: Case
    /** The admin wants to do something about the person. */
    onmoderate: (username: string) => void
    /** The report has an outcome now, or another one. */
    onclose: (report: Case) => void
    /** The reported message is gone for everyone. */
    ondelete: (messageId: number) => void
  } = $props()

  const id = $props.id()

  let outcome = $state(untrack(() => report.outcome ?? ''))
  let tooLong = $derived(lengthOf(outcome) - MAX_OUTCOME)
  /** Whether the admin may be about to delete the message. */
  let isOpened = $state(false)
  let isBusy = $state(false)
  /** Why something did not work. */
  let problem = $state('')

  let title: HTMLElement

  let label = $derived(reasons.find(({ value }) => value === report.reason)?.label)

  /** Sends a request, unless the last one is not over yet. Returns whether it worked. */
  async function ask(address: string, body: object): Promise<boolean> {
    if (isBusy) return false
    isBusy = true
    problem = ''
    const result = await post(address, body)
    isBusy = false
    problem = result.problem
    return !problem
  }

  async function submit(event: SubmitEvent) {
    event.preventDefault()
    const text = outcome.trim()
    if (await ask('/admin/outcome', { id: report.id, outcome: text })) {
      onclose({ ...report, outcome: text })
    }
  }

  async function remove(messageId: number) {
    if (!(await ask('/admin/delete-message', { id: messageId }))) return
    ondelete(messageId)
    // The buttons for this go away.
    await tick()
    title.focus()
  }

  /** Browsers count some characters as two, so they cannot check this by themselves. */
  function check(field: HTMLTextAreaElement) {
    field.setCustomValidity(tooLong > 0 ? `An outcome has at most ${MAX_OUTCOME} characters.` : '')
  }
</script>

<article aria-labelledby="{id}-title">
  <h3
    id="{id}-title"
    tabindex="-1"
    {@attach (element) => {
      title = element
    }}
  >
    {label}: {report.reported}
  </h3>
  <p>
    {report.reporter} has reported {report.message_text === null ? 'them' : 'a message of them'},
    <time datetime={report.reported_at}>{describeTime(report.reported_at)}</time>
  </p>
  {#if report.message_text !== null}
    <p id="{id}-message">Message</p>
    <blockquote aria-labelledby="{id}-message"><bdi>{report.message_text}</bdi></blockquote>
  {/if}
  {#if report.note !== null}
    <p id="{id}-note">Note of {report.reporter}</p>
    <blockquote aria-labelledby="{id}-note"><bdi>{report.note}</bdi></blockquote>
  {/if}
  <div class="tools">
    <button onclick={() => onmoderate(report.reported)}>Moderate {report.reported}</button>
    {#if report.message_id !== null}
      <button aria-expanded={isOpened} onclick={() => (isOpened = !isOpened)}>
        Delete the message
      </button>
    {/if}
  </div>
  {#if report.message_id !== null && isOpened}
    <div class="tools">
      <span>You cannot get it back. The copy in this report stays.</span>
      <button aria-disabled={isBusy} onclick={() => remove(report.message_id!)}>
        Delete for everyone
      </button>
    </div>
  {/if}
  <form onsubmit={submit}>
    <label for="{id}-outcome">Outcome</label>
    <textarea
      id="{id}-outcome"
      rows="2"
      dir="auto"
      autocomplete="off"
      required
      aria-describedby="{id}-hint"
      bind:value={outcome}
      {@attach check}
    ></textarea>
    <p id="{id}-hint" class="hint" role="status">
      {#if tooLong > 0}
        This is {tooLong} {tooLong === 1 ? 'character' : 'characters'} too long.
      {:else}
        What you have done about it. Only admins can read this.
      {/if}
    </p>
    <button aria-disabled={isBusy}>
      {report.outcome === null ? 'Close the report' : 'Change the outcome'}
    </button>
  </form>
  <p class="problem" role="alert">{problem}</p>
</article>

<style>
  article,
  form {
    display: grid;
    gap: 0.5rem;
  }

  h3,
  p {
    margin: 0;
  }

  h3:focus {
    outline: none;
  }

  blockquote {
    max-height: 12rem;
    margin: 0;
    padding-inline-start: 0.75rem;
    border-inline-start: 3px solid GrayText;
    overflow-y: auto;
    white-space: pre-wrap;
  }

  .tools {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.5rem;
  }

  label,
  .problem {
    font-weight: bold;
  }

  textarea {
    box-sizing: border-box;
    width: 100%;
    padding: 0.5rem;
    font: inherit;
    resize: vertical;
  }

  .hint {
    font-size: 0.875rem;
  }

  form button {
    justify-self: start;
  }
</style>
