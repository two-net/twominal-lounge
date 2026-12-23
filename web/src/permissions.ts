import { isDesktop } from './elsewhere.svelte'

/** What the browser has to ask the user for. */
export type InputName = 'microphone' | 'camera'

/** What still works without the device. */
const without: Record<InputName, string> = {
  microphone: 'You can hear others',
  camera: 'Everything else works',
}

/** Says why a device does not open, and what the user can do about it (VOC-10). */
export async function explain(device: InputName, error: DOMException): Promise<string> {
  const rest = without[device]
  if (error.name === 'NotAllowedError') {
    return `${await howToAllow(device, error)} ${rest} without it.`
  }
  if (error.name === 'NotFoundError') {
    // Firefox also says this if the system hides them all.
    return `No ${device} was found. If there is one, ${howToAllowInSystem(device)} ${rest} without one.`
  }
  return `Your ${device} does not work now. Another app may be using it. ${rest} without it.`
}

/** Says why nothing is shared, unless the user has just closed the question of the browser. */
export function explainShare(error: DOMException): string {
  // Only Chrome and Edge say that it was the system. Firefox says that it found nothing.
  const isSystem = /system/i.test(error.message) || error.name === 'NotFoundError'
  if (error.name === 'NotAllowedError' && !isSystem) {
    // Safari and the desktop app on a Mac show the system's own list, which needs no permission.
    return ''
  }
  if (isSystem && navigator.userAgent.includes('Mac OS X')) {
    return `Your system does not let ${browser()} share the screen. To allow it, open System Settings, choose Privacy & Security and then Screen & System Audio Recording, turn on ${browser()}, and restart it.`
  }
  return 'Nothing is shared, because your system did not allow it or did not answer. Try again.'
}

/** Says why there are no notifications, and what the user can do about it. */
export function explainNotifications(): string {
  return `The lounge is not allowed to show notifications in ${browser()}. To allow them, ${howToAllowNotifications()}`
}

/** Goes on after a comma. */
function howToAllowNotifications(): string {
  switch (browser()) {
    case 'Chrome':
      return 'click the icon to the left of the address, and turn on Notifications.'
    case 'Edge':
      return 'click the icon to the left of the address, and set Notifications to Allow.'
    case 'Firefox':
      return 'click the crossed-out speech bubble to the left of the address, and remove the block with the X beside it.'
    case 'Safari':
      return 'open Settings in the Safari menu, choose Websites and then Notifications, and set this page to Allow.'
    default:
      return "open the browser's settings for this page, and allow notifications."
  }
}

async function howToAllow(device: InputName, error: DOMException): Promise<string> {
  // The desktop app itself has nothing against it.
  const state = isDesktop ? 'granted' : await permission(device)
  // Only Chrome and Edge say that it was the system. In the others, it shows because the
  // browser has nothing against it.
  if (/system/i.test(error.message) || state === 'granted') {
    return `Your system does not let ${browser()} use the ${device}. To allow it, ${howToAllowInSystem(device)}`
  }
  const name = browser()
  const asksAgain = name === 'Chrome' || name === 'Edge'
  if (state === 'prompt' && asksAgain) {
    return `The lounge cannot use your ${device} yet. Try again, and choose Allow when ${name} asks.`
  }
  return `The lounge is not allowed to use your ${device} in ${name}. To allow it, ${howToAllowInBrowser(device)}`
}

/** What the browser itself has to say about the device, if it tells. */
async function permission(device: InputName): Promise<PermissionState | undefined> {
  try {
    return (await navigator.permissions.query({ name: device })).state
  } catch {
    return undefined
  }
}

function browser(): string {
  if (isDesktop) return 'Twominal Lounge'
  // The names of the others are in there too, so the order matters.
  const { userAgent } = navigator
  if (userAgent.includes('Edg/')) return 'Edge'
  if (userAgent.includes('Firefox/')) return 'Firefox'
  if (userAgent.includes('Chrome/')) return 'Chrome'
  if (userAgent.includes('Safari/')) return 'Safari'
  return 'this browser'
}

/** Goes on after a comma. */
function howToAllowInBrowser(device: InputName): string {
  const name = device === 'microphone' ? 'Microphone' : 'Camera'
  switch (browser()) {
    case 'Chrome':
      return `click the icon to the left of the address, turn on ${name}, and try again.`
    case 'Edge':
      return `click the icon to the left of the address, set ${name} to Allow, and try again.`
    case 'Firefox':
      return `click the crossed-out ${device} to the left of the address, remove the block with the X beside it, and try again.`
    case 'Safari':
      return `open Settings in the Safari menu, choose Websites and then ${name}, set this page to Allow, and reload it.`
    default:
      return `open the browser's settings for this page, allow the ${device}, and try again.`
  }
}

/** Goes on after a comma. */
function howToAllowInSystem(device: InputName): string {
  const name = device === 'microphone' ? 'Microphone' : 'Camera'
  const { userAgent } = navigator
  if (userAgent.includes('Mac OS X')) {
    return `open System Settings, choose Privacy & Security and then ${name}, turn on ${browser()}, and restart it.`
  }
  if (userAgent.includes('Windows')) {
    return `open the Windows settings, choose Privacy & security and then ${name}, turn on access for desktop apps, and try again.`
  }
  return `allow the ${device} in the settings of your system, and try again.`
}
