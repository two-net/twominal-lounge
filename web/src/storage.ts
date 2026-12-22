/**
 * What the app remembers on this device. The browser can refuse to keep anything. Nothing
 * depends on it then, and the user only has to choose again next time.
 */
export function recall(name: string): unknown {
  try {
    return JSON.parse(localStorage.getItem(name) ?? 'null') ?? undefined
  } catch {
    return undefined
  }
}

/** Remembers something under a name, or forgets it if there is no value. */
export function remember(name: string, value: unknown) {
  try {
    if (value === undefined) localStorage.removeItem(name)
    else localStorage.setItem(name, JSON.stringify(value))
  } catch {
    // It lasts until the page is closed.
  }
}
