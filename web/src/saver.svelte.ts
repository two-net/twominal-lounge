/** A setting that the account keeps. */
interface Setting<Value> {
  /** What the app has now. */
  current: () => Value
  /** Changes what the app has now. */
  use: (value: Value) => void
  /** Tells the service, as `post` does. */
  send: (value: Value) => Promise<{ problem: string }>
}

/**
 * Saves a setting to the account. The app changes it first, so that it applies at once (SET-1),
 * and goes back if the service does not save it.
 */
export class Saver<Value> {
  /** Why the last change was not saved, ready to show. */
  problem = $state('')
  #setting: Setting<Value>
  /** What the account has. */
  #saved: Value
  #isSaving = false

  constructor(setting: Setting<Value>) {
    this.#setting = setting
    this.#saved = setting.current()
  }

  /** Saves what the app has now. */
  async save() {
    const { current, use, send } = this.#setting
    this.problem = ''
    // One at a time, or an older one could be the last to arrive.
    if (this.#isSaving) return
    this.#isSaving = true
    while (current() !== this.#saved) {
      const latest = current()
      const { problem } = await send(latest)
      if (problem) {
        this.problem = problem
        use(this.#saved)
      } else {
        this.#saved = latest
      }
    }
    this.#isSaving = false
  }
}
