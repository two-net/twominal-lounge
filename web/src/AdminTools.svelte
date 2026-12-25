<script lang="ts">
  import { tick, untrack } from 'svelte'
  import type { Case, CasePage } from './admin'
  import AdminReport from './AdminReport.svelte'
  import { keepFocus } from './focus'
  import { appear } from './motion.svelte'
  import News from './News.svelte'
  import PersonTools from './PersonTools.svelte'
  import { post } from './post'

  /**
   * Reports, and what an admin can do about them and about people (MOD-4). It begins with a person
   * if there is a `username`.
   */
  let { username, onclose }: { username: string; onclose: () => void } = $props()

  const views = [
    { name: 'open', label: 'Open reports' },
    { name: 'done', label: 'Done' },
    { name: 'person', label: 'Find a person' },
  ] as const

  type View = (typeof views)[number]['name']

  /** Who the tools for a person are about. */
  let subject = $state(untrack(() => username))
  let view = $state<View>(untrack(() => (username ? 'person' : 'open')))
  /** The latest one comes first. */
  let reports = $state.raw<Case[]>([])
  let hasMore = $state(false)
  let isLoading = $state(false)
  /** What has become of the last thing that the admin did. */
  let news = $state('')
  /** Why it did not work. */
  let problem = $state('')
  /** Only the answer to the last request counts. */
  let latest = 0

  let dialog: HTMLDialogElement
  let nav: HTMLElement

  if (untrack(() => view) !== 'person') load()

  /** Loads the latest reports, or those from before the ones that are here. */
  async function load(isOlder = false) {
    if (isOlder && isLoading) return
    const request = ++latest
    const before = isOlder ? reports.at(-1)?.id : undefined
    if (!isOlder) reports = []
    isLoading = true
    problem = ''
    const result = await post('/admin/reports', { is_done: view === 'done', before })
    if (request !== latest) return
    isLoading = false
    problem = result.problem
    if (problem) return
    const page = result.answer as CasePage
    reports = [...reports, ...page.reports]
    hasMore = page.has_more
  }

  function choose(next: View) {
    view = next
    subject = news = problem = ''
    latest++
    isLoading = hasMore = false
    if (view !== 'person') load()
  }

  function moderate(name: string) {
    choose('person')
    subject = name
  }

  /** A report goes to the other list once it has an outcome, and stays there. */
  async function close(report: Case) {
    news = `You have recorded the outcome of the report about ${report.reported}.`
    if (view === 'done') {
      reports = reports.map((other) => (other.id === report.id ? report : other))
      return
    }
    const index = reports.findIndex(({ id }) => id === report.id)
    reports = reports.filter(({ id }) => id !== report.id)
    await tick()
    // The next one takes its place.
    const titles = dialog.querySelectorAll<HTMLElement>('h3')
    titles[Math.min(index, titles.length - 1)]?.focus()
  }

  /** There can be more than one report of the same message. */
  function forget(messageId: number) {
    news = 'You have deleted the message for everyone.'
    reports = reports.map((report) =>
      report.message_id === messageId ? { ...report, message_id: null } : report,
    )
  }

  /** The browser then keeps the focus inside, and gives it back at the end. */
  function open(element: HTMLDialogElement) {
    dialog = element
    dialog.showModal()
  }

  /** The first report or the person, once they are here. */
  const start = () =>
    dialog.querySelector<HTMLElement>('h3') ?? nav.querySelector<HTMLElement>('[aria-current]')
</script>

<dialog
  aria-labelledby="admin-title"
  {onclose}
  {@attach open}
  {@attach keepFocus(start)}
  in:appear={{ y: 12 }}
>
  <h2 id="admin-title">Admin tools</h2>
  <nav
    aria-label="Kinds of admin tools"
    {@attach (element) => {
      nav = element
    }}
  >
    {#each views as { name, label } (name)}
      <button aria-current={view === name ? 'true' : undefined} onclick={() => choose(name)}>
        {label}
      </button>
    {/each}
  </nav>
  <p role="status">{news}</p>
  <p role="alert">{problem}</p>

  {#if view === 'person'}
    {#key subject}
      <PersonTools username={subject} />
    {/key}
  {:else}
    <!-- Safari only calls it a list with this role, because it has no bullets. -->
    <ul
      role="list"
      aria-label={view === 'open' ? 'Open reports' : 'Reports that are done'}
    >
      {#each reports as report (report.id)}
        <li>
          <AdminReport {report} onmoderate={moderate} onclose={close} ondelete={forget} />
        </li>
      {:else}
        {#if isLoading}
          <li>Loading…</li>
        {:else if !problem}
          <li>{view === 'open' ? 'There are no open reports.' : 'No report is done yet.'}</li>
        {/if}
      {/each}
    </ul>
    {#if hasMore}
      <button aria-disabled={isLoading} onclick={() => load(true)}>Show older reports</button>
    {/if}
  {/if}

  <div class="buttons">
    <button onclick={() => dialog.close()}>Close</button>
  </div>
  <News />
</dialog>

<style>
  dialog {
    width: 36rem;
    max-width: calc(100vw - 2rem);
    box-sizing: border-box;
    text-align: start;
    overflow-wrap: anywhere;
  }

  h2 {
    margin-top: 0;
  }

  nav {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
    margin-bottom: 1rem;
  }

  /* The line shows which one it is without any color. */
  [aria-current] {
    font-weight: bold;
    text-decoration: underline 2px;
    text-underline-offset: 0.25em;
  }

  ul {
    margin: 0;
    padding: 0;
    list-style: none;
  }

  li {
    padding-block: 1rem;
    border-top: 1px solid color-mix(in srgb, currentColor 20%, transparent);
  }

  .buttons {
    margin-top: 1rem;
  }

  p {
    margin-block: 0 1rem;
    font-weight: bold;
  }

  /* Still there for screen readers, which only notice a change to what they know. */
  p:empty {
    margin: 0;
  }
</style>
