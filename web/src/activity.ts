/** The shortest time between two reports. Moving the pointer would send far too many. */
const REPORT_GAP_MS = 10_000

/**
 * Reports that the user is active, so that the service knows when they are away (STA-1).
 * A report always follows the latest activity, so nobody is away too early.
 */
export class Activity {
  #report: () => void
  #last = -Infinity
  #timer: ReturnType<typeof setTimeout> | undefined

  constructor(report: () => void) {
    this.#report = report
  }

  /** Call this whenever the user does something. */
  note() {
    // The next report counts for this too.
    if (this.#timer !== undefined) return
    const wait = this.#last + REPORT_GAP_MS - performance.now()
    if (wait > 0) this.#timer = setTimeout(() => this.#send(), wait)
    else this.#send()
  }

  /** Forgets the reports so far, because a new connection does not know about them. */
  startOver() {
    clearTimeout(this.#timer)
    this.#timer = undefined
    this.#last = -Infinity
  }

  #send() {
    this.#timer = undefined
    this.#last = performance.now()
    this.#report()
  }
}
