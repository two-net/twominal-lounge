import { emotes, type Emote } from './emotes'
import type { Facing } from './map'

/**
 * What the keys do (SET-2). They go by their position on the keyboard, so that they are next
 * to each other on every one, and work in every script.
 */

export const walkKeys: Record<string, Facing> = {
  ArrowUp: 'up',
  ArrowDown: 'down',
  ArrowLeft: 'left',
  ArrowRight: 'right',
  KeyW: 'up',
  KeyS: 'down',
  KeyA: 'left',
  KeyD: 'right',
}

export const emoteKeys: Record<string, Emote> = Object.fromEntries(
  emotes.map((emote, index) => [`Digit${index + 1}`, emote]),
)

export const INTERACT_KEY = 'KeyE'

export const CHAT_KEY = 'KeyT'

export const ATTACK_KEY = 'KeyF'

/** Unlike the ones above, this also works while the map is not in focus (SET-3). */
export const MUTE_KEY = 'KeyM'

/** Every key that cannot get another job (SET-4). */
const taken = new Set([
  ...Object.keys(walkKeys),
  ...Object.keys(emoteKeys),
  INTERACT_KEY,
  CHAT_KEY,
  ATTACK_KEY,
  MUTE_KEY,
  // Lists and sliders
  ...['Home', 'End', 'PageUp', 'PageDown'],
  // The browser and the system
  ...['Escape', 'Tab', 'Enter', 'NumpadEnter', 'Space', 'ContextMenu'],
  ...['ControlLeft', 'ControlRight', 'AltLeft', 'AltRight', 'MetaLeft', 'MetaRight'],
  // These switch something on or off, so not every system tells when they go up.
  ...['CapsLock', 'NumLock', 'ScrollLock', 'Fn', 'FnLock'],
])

/** Whether a key can get a job. Those on a touchscreen have no position, and so no code. */
export function isFree(code: string): boolean {
  return !!code && code !== 'Unidentified' && !taken.has(code)
}

/** What the account calls a key, for example `V` or `ShiftLeft`. */
export function keyName(code: string): string {
  return code.replace(/^(Key|Digit)(?=.$)/, '')
}

/** What the user calls a key, for example `V` or `Shift Left`. */
export function keyLabel(name: string): string {
  return name.replace(/(?<=[a-z])(?=[A-Z\d])/g, ' ')
}

/** What the user calls keys that they hold together, for example `Control Left + Space`. */
export function keysLabel(codes: string[]): string {
  const isMac = navigator.userAgent.includes('Mac OS X')
  return codes
    .map((code) => {
      const name = isMac ? code.replace(/^Alt/, 'Option') : code
      return keyLabel(keyName(name.replace(/^Meta/, isMac ? 'Command' : 'Windows')))
    })
    .join(' + ')
}

/** Input fields that the user does not type in. */
const controls = ['button', 'checkbox', 'color', 'file', 'image', 'radio', 'range', 'reset', 'submit']

/** Whether keys write something there, and must not do anything else (SET-3). */
export function isTextField(target: EventTarget | null): boolean {
  if (target instanceof HTMLInputElement) return !controls.includes(target.type)
  if (target instanceof HTMLTextAreaElement) return true
  return target instanceof HTMLElement && target.isContentEditable
}
