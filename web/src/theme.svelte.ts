import { invoke } from '@tauri-apps/api/core'
import { isDesktop } from './elsewhere.svelte'
import { recall, remember } from './storage'

/** The colors of the app. With `'system'`, they are those of the device (THM-1, THM-2). */
export type Theme = 'system' | 'dark' | 'light'

/** What the theme is remembered under. `index.html` reads it too, before this is there. */
const NAME = 'theme'

/**
 * The theme that the app has now. Every color follows from the `color-scheme` of the page:
 * the styles use the colors of the browser, or `light-dark()`.
 */
class AppTheme {
  /** Change it with {@link use}. */
  current = $state<Theme>('system')

  constructor() {
    // The same one that `index.html` has chosen
    this.use((document.documentElement.dataset.theme ?? recall(NAME) ?? 'system') as Theme)
  }

  /** Changes to a theme at once, and remembers it on this device for the next time (THM-4). */
  use(theme: Theme) {
    this.current = theme
    // Without one of its own, the page follows the device, also when that changes.
    document.documentElement.style.colorScheme = theme === 'system' ? '' : theme
    remember(NAME, theme === 'system' ? undefined : theme)
    // For the window around the page, and for the next launch. The page does not need it.
    if (isDesktop) invoke('set_theme', { theme }).catch(() => {})
  }
}

export const appTheme = new AppTheme()
