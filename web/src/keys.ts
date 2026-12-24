import type { Facing } from './map'

/**
 * The names of keys. They go by their position on the keyboard, so that they are next to each
 * other on every one, and work in every script. What each key does is in `keys.svelte.ts`.
 */

/** These always walk (SET-2). They cannot get another job, because lists and sliders need them. */
export const arrowKeys: Record<string, Facing> = {
  ArrowUp: 'up',
  ArrowLeft: 'left',
  ArrowDown: 'down',
  ArrowRight: 'right',
}

/** Every other key that cannot get a job. */
const needed = new Set([
  // Lists and sliders
  ...['Home', 'End', 'PageUp', 'PageDown'],
  // The browser and the system
  ...['Escape', 'Tab', 'Enter', 'NumpadEnter', 'Space', 'ContextMenu'],
  ...['ControlLeft', 'ControlRight', 'AltLeft', 'AltRight', 'MetaLeft', 'MetaRight'],
  // These switch something on or off, so not every system tells when they go up.
  ...['CapsLock', 'NumLock', 'ScrollLock', 'Fn', 'FnLock'],
])

/** Whether a key can get a job. Those on a touchscreen have no position, and so no code. */
export function canHaveJob(code: string): boolean {
  return !!code && code !== 'Unidentified' && !needed.has(code)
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

/**
 * Whether keys write something there, and must not do anything else (SET-3). In a list, they find
 * the choice that begins with them.
 */
export function isTextField(target: EventTarget | null): boolean {
  if (target instanceof HTMLInputElement) return !controls.includes(target.type)
  if (target instanceof HTMLTextAreaElement || target instanceof HTMLSelectElement) return true
  return target instanceof HTMLElement && target.isContentEditable
}
