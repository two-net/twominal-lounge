import { invoke } from '@tauri-apps/api/core'
import { cubicOut } from 'svelte/easing'
import type { TransitionConfig } from 'svelte/transition'
import { isDesktop } from './elsewhere.svelte'

/** Whether less moves in the app. With `'system'`, that is as the device says (ANI-5). */
export type ReducedMotion = 'system' | 'on' | 'off'

/**
 * How much moves in the app now. Everything that moves asks this and never the device, or the
 * choice of the user would not count.
 */
class AppMotion {
  /** Change it with {@link use}. */
  current = $state<ReducedMotion>('system')
  /** What the device says, which can change at any time. */
  #isReducedOnDevice = $state(false)
  /**
   * Whether nothing should shake, flash or repeat only for decoration, and panels should not
   * slide. Avatars and pets still walk.
   */
  isReduced = $derived(
    this.current === 'system' ? this.#isReducedOnDevice : this.current === 'on',
  )

  constructor() {
    const device = matchMedia('(prefers-reduced-motion: reduce)')
    this.#isReducedOnDevice = device.matches
    device.addEventListener('change', () => (this.#isReducedOnDevice = device.matches))
  }

  /** Changes this at once. The account keeps it, and the service tells it at every visit. */
  use(choice: ReducedMotion) {
    this.current = choice
    // For the splash screen of the next launch, which shows before the service can tell
    if (isDesktop) invoke('set_reduced_motion', { choice }).catch(() => {})
  }
}

export const appMotion = new AppMotion()

/**
 * How long everything in the interface takes that moves once. It can be 200 ms at most (ANI-4).
 * The colors of a new theme have the same time in `App.svelte`.
 */
const INTERFACE_MS = 150

/**
 * Lets a part of the page fade in, and slide from as many pixels away as this says. Use it with
 * `in:`. Clicks and keys work from the start. There is nothing like it for parts that go away,
 * because Svelte would keep them on the page without letting anyone use them.
 */
export function appear(
  _: Element,
  { x = 0, y = 0 }: { x?: number; y?: number } = {},
): TransitionConfig {
  const slides = (x || y) && !appMotion.isReduced
  return {
    duration: INTERFACE_MS,
    easing: cubicOut,
    css: (part, left) => {
      return `opacity: ${part}${slides ? `; translate: ${x * left}px ${y * left}px` : ''}`
    },
  }
}

/** The shortest time until the same thing can begin again, which is less than three times a second. */
const FLASH_GAP_MS = 400

/** Keeps what many people can cause at once from flashing (ANI-6). */
export class Pace<Name> {
  #now = 0
  #begunAt = new Map<Name, number>()

  /** Lets time pass. */
  advance(ms: number) {
    this.#now += ms
  }

  /** Whether something can begin now. If so, this counts as the beginning. */
  allows(name: Name): boolean {
    const begunAt = this.#begunAt.get(name) ?? -Infinity
    if (this.#now - begunAt < FLASH_GAP_MS) return false
    this.#begunAt.set(name, this.#now)
    return true
  }
}
