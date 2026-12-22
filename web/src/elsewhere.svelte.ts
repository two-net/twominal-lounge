import { Channel, invoke, isTauri } from '@tauri-apps/api/core'
import { recall, remember } from './storage'

/** Whether this is the desktop app, which can do more than a browser. See `desktop/`. */
export const isDesktop = isTauri()

/** Whether keys can be used. See `desktop/src/key.rs`. */
type Answer = 'ready' | 'unknown' | 'not_allowed'

/** What the choice is remembered under. */
const NAME = 'push_to_talk_elsewhere'

/** The key for push to talk that works while another app is in front, only on desktop (PTT-7). */
class KeyElsewhere {
  /**
   * What browsers call the keys that the user has to hold together. There are none by
   * default, so typing in another app never opens the microphone by surprise.
   */
  codes = $state.raw((recall(NAME) as string[] | undefined) ?? [])
  /** Whether the system lets the app know about the keys, as far as it has told. */
  isAllowed = $state(true)
  /** Whether the desktop app looks at the keys now. */
  isWatched = $state(false)
  /** Whether the user is choosing a key, which must not open the microphone. */
  isChoosing = false
  /** One after the other, because only the last one counts. */
  #last: Promise<unknown> = Promise.resolve()

  /**
   * Changes to other keys at once, and remembers them on this device (SET-1). The system may
   * ask the user first. Returns whether these keys can be used at all.
   */
  async choose(codes: string[]): Promise<boolean> {
    const answer = codes.length ? await invoke<Answer>('check_key', { codes }) : 'ready'
    if (answer === 'unknown') return false
    this.isAllowed = answer !== 'not_allowed'
    this.codes = codes
    remember(NAME, codes.length ? codes : undefined)
    return true
  }

  /**
   * Tells when the user holds the keys and when they have released them, until the returned
   * function is called. In an effect, this follows every change of the keys.
   */
  watch(onchange: (isHeld: boolean) => void): () => void {
    const { codes } = this
    let isOver = false
    this.#watch(codes, (isHeld) => {
      if (!isOver) onchange(isHeld)
    }).then((answer) => {
      if (isOver) return
      this.isAllowed = answer !== 'not_allowed'
      this.isWatched = answer === 'ready' && !!codes.length
    })
    return () => {
      isOver = true
      this.isWatched = false
      this.#watch([])
      onchange(false)
    }
  }

  /** Tries again in case the user comes back from allowing it in the system. */
  retry() {
    if (!this.isAllowed) this.codes = [...this.codes]
  }

  /** Ignores the keys until the returned function is called. */
  pause(): () => void {
    this.isChoosing = true
    return () => (this.isChoosing = false)
  }

  #watch(codes: string[], onchange?: (isHeld: boolean) => void): Promise<Answer> {
    const onChange = new Channel(onchange)
    const answer = this.#last.then(() => invoke<Answer>('watch_key', { codes, onChange }))
    this.#last = answer.catch(() => {})
    return answer
  }
}

export const elsewhere = new KeyElsewhere()
