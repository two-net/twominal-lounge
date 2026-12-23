import { Channel, invoke } from '@tauri-apps/api/core'
import { isDesktop } from './elsewhere.svelte'
import { recall, remember } from './storage'

/** What the choice is remembered under. */
const NAME = 'notifications'

/** Something to tell the user, also while another app is in front. */
interface Notice {
  /** The ID of the message that it is about. */
  id: number
  title: string
  body: string
  /** Whether it comes without a sound (STA-1). */
  isSilent: boolean
  onclick: () => void
}

/**
 * Notifications of the system. They go through the browser on the web, if the user allows it,
 * and through the desktop app on desktop (PLT-1).
 */
class Notifications {
  /** Whether the user wants them on this device (SET-1). */
  isOn = $state(recall(NAME) !== false)
  /** What the browser has to say. Until the user has answered, it is `'default'`. */
  permission = $state<NotificationPermission>(currentPermission())
  /** By message ID. The browser forgets what to do on a click if nothing else knows them. */
  #shown = new Map<number, Notification>()

  /** Browsers only ask right after the user has clicked something. */
  get canAsk(): boolean {
    return this.isOn && this.permission === 'default'
  }

  /** Applies at once, and asks the user if the browser has to. */
  async turn(isOn: boolean) {
    this.isOn = isOn
    remember(NAME, isOn ? undefined : false)
    if (this.canAsk) await this.ask()
  }

  async ask() {
    this.permission = await Notification.requestPermission()
  }

  /** The user can also change it in the browser. */
  refresh() {
    this.permission = currentPermission()
  }

  show({ id, title, body, isSilent, onclick }: Notice) {
    this.refresh()
    if (!this.isOn || this.permission !== 'granted') return
    if (isDesktop) {
      // It tells about a click, and brings the window to the front by itself.
      invoke('notify', { title, body, isSilent, onClick: new Channel(onclick) }).catch(() => {})
      return
    }
    const notification = new Notification(title, { body, silent: isSilent })
    this.#shown.set(id, notification)
    notification.addEventListener('close', () => this.#shown.delete(id))
    notification.addEventListener('click', () => {
      window.focus()
      notification.close()
      onclick()
    })
  }

  /**
   * Takes away the notification about a message, if it still shows. The desktop app cannot do
   * that, so it stays there until the user does something about it.
   */
  close(id: number) {
    this.#shown.get(id)?.close()
  }
}

function currentPermission(): NotificationPermission {
  if (isDesktop) return 'granted'
  // Some browsers have none.
  return 'Notification' in window ? Notification.permission : 'denied'
}

export const notifications = new Notifications()
