import type { Page } from '@playwright/test'
import { focused, tabThrough } from './checks'
import { expect, map, newName, PASSWORD, test, walkTo } from './lounge'

/** Uses the app with nothing but a keyboard (ACS-1). */

/** Goes to a control with Tab, as people do. */
async function tabTo(
  page: Page,
  role: Parameters<Page['getByRole']>[0],
  options: string | RegExp | { checked: boolean },
) {
  const isName = typeof options === 'string' || options instanceof RegExp
  const control = page.getByRole(role, isName ? { name: options } : options).first()
  await expect(control).toBeVisible()
  for (let count = 0; count < 100; count++) {
    if (await control.evaluate((element) => element === document.activeElement)) return control
    await page.keyboard.press('Tab')
  }
  throw new Error(`Tab does not lead to ${control}`)
}

async function press(page: Page, name: string | RegExp) {
  await tabTo(page, 'button', name)
  await page.keyboard.press('Enter')
}

/** Checks that the focus is on something that is still there. */
async function expectFocus(page: Page, what: string) {
  await expect
    .poll(() => page.evaluate(() => document.activeElement!.matches('body, dialog')), what)
    .toBe(false)
}

test('from signing up to the settings', async ({ enter, newPage }) => {
  const other = await enter('other')
  const page = await newPage()
  await page.goto('/')
  await tabThrough(page, 'Sign in')
  await press(page, 'Create an account')
  await expect(page.getByRole('heading', { name: 'Create an account' })).toBeFocused()
  await tabThrough(page, 'Create an account')

  const name = newName('new')
  await tabTo(page, 'textbox', 'Username')
  await page.keyboard.type(name)
  await page.keyboard.press('Tab')
  await page.keyboard.type(PASSWORD)
  await press(page, 'Create account')
  await expect(page.getByRole('heading', { name: 'Save your recovery code' })).toBeFocused()
  await tabThrough(page, 'Recovery code')
  await press(page, 'I have saved it')
  await expect(page.getByRole('heading', { name: 'Choose your avatar' })).toBeFocused()
  await tabThrough(page, 'Avatar')
  const size = page.viewportSize()!
  for (const height of [600, 400]) {
    await page.setViewportSize({ width: 320, height })
    await tabThrough(page, `Avatar, at 320 × ${height}`)
    await tabThrough(page, `Avatar, at 320 × ${height}, backwards`, 'Shift+Tab')
  }
  await page.setViewportSize(size)
  await tabTo(page, 'radio', { checked: true })
  await page.keyboard.press('ArrowRight')
  await press(page, 'Next')
  await tabTo(page, 'radio', { checked: false })
  await page.keyboard.press('Space')
  await tabThrough(page, 'Pet')
  await press(page, 'Next')
  await expect(page.getByRole('heading', { name: /^Check your microphone/ })).toBeFocused()
  await tabThrough(page, 'Device check')
  await press(page, 'Enter the lounge')
  await expect(map(page)).toBeFocused()
  await tabThrough(page, 'Lounge')
  await tabThrough(page, 'Lounge, backwards', 'Shift+Tab')

  // The chat opens from the map, and Escape leads back.
  await tabTo(page, 'application', /^Map/)
  await page.keyboard.press('t')
  await expect(page.getByLabel('Your message')).toBeFocused()
  await page.keyboard.type(`${name} is here`)
  await page.keyboard.press('Enter')
  await expect(page.getByRole('log').getByText(`${name} is here`)).toBeVisible()
  await expect(page.getByLabel('Your message')).toHaveValue('')
  await page.keyboard.type(`${name} is still here`)
  await press(page, 'Send')
  await expect(page.getByRole('log').getByText(`${name} is still here`)).toBeVisible()
  await expect(page.getByLabel('Your message')).toBeFocused()
  await tabThrough(page, 'Chat')
  await tabTo(page, 'textbox', 'Your message')
  await page.keyboard.press('Escape')
  await expect(map(page)).toBeFocused()

  await press(page, 'Settings')
  await expect(page.getByRole('dialog')).toBeVisible()
  await tabThrough(page, 'Settings')
  await tabTo(page, 'radio', 'System')
  await page.keyboard.press('ArrowRight')
  await expect(page.getByRole('radio', { name: 'Dark' })).toBeChecked()
  await expect(page.locator('html')).toHaveCSS('color-scheme', 'dark')
  await tabThrough(page, 'Settings in dark')
  await page.keyboard.press('Escape')
  await expect(map(page)).toBeFocused()

  await press(page, /^People/)
  await expect(page.getByLabel('Find by name')).toBeFocused()
  await page.keyboard.type(other.name)
  await page.keyboard.press('ArrowDown')
  await page.keyboard.press('Enter')
  await tabThrough(page, 'People list')
  await press(page, `Message ${other.name}`)
  await expect(page.getByLabel('Your message')).toBeFocused()
  await page.keyboard.type('Hello, you')
  await page.keyboard.press('Enter')
  await expect(other.page.getByText('(1 unread)')).toBeVisible()
})

test('the focus stays when its button goes away', async ({ enter }) => {
  const other = await enter('other')
  const user = await enter('someone')
  const { page } = user

  await press(page, 'Settings')
  await page.evaluate(() => {
    // Browsers in tests never ask the user. This one does, until it has an answer.
    Object.defineProperty(Notification, 'permission', { get: () => 'default', configurable: true })
    Notification.requestPermission = async () => {
      Object.defineProperty(Notification, 'permission', { get: () => 'granted' })
      return 'granted'
    }
    // As if the user came back from somewhere else, because the app looks again then
    window.dispatchEvent(new Event('focus'))
  })
  await press(page, /^Allow notifications/)
  await expect(page.getByRole('checkbox', { name: 'Notifications' })).toBeFocused()
  await page.keyboard.press('Escape')

  await walkTo(user, other)
  await press(page, 'Share screen or window')
  await expect(page.getByLabel(/^Point at your share/)).toBeVisible()
  await expectFocus(page, 'after starting a share')
  await page.setViewportSize({ width: 700, height: 500 })
  await tabThrough(page, 'Lounge with a share, in a small window')
  await tabThrough(page, 'Lounge with a share, in a small window, backwards', 'Shift+Tab')
  await page.setViewportSize({ width: 1280, height: 900 })
  // The first one is in the notice, which goes away.
  await press(page, 'Stop sharing')
  await expect(page.getByLabel(/^Point at your share/)).toBeHidden()
  await expect(map(page)).toBeFocused()

  await press(page, 'Turn on camera')
  await expect(page.getByRole('button', { name: 'Turn off camera' })).toBeFocused()

  // The service has nothing more to say, so the lounge goes away as a whole.
  await press(page, 'Sign out')
  await expect(page.getByRole('heading', { name: 'Sign in' })).toBeFocused()
  await press(page, 'Use your recovery code')
  await expect(page.getByRole('heading', { name: 'Set a new password' })).toBeFocused()
})

test('blocking and unblocking', async ({ enter }) => {
  const others = [await enter('first'), await enter('second')]
  const { page, heard } = await enter('someone')
  await press(page, /^People/)
  for (const { name } of others) {
    await page.getByRole('button', { name }).first().focus()
    await page.keyboard.press('Enter')
    await press(page, `Block ${name}`)
    await expect.poll(heard).toContain(`You have blocked ${name}, who is not told.`)
    await expect(page.getByRole('button', { name: `Unblock ${name}` })).toBeFocused()
  }
  await page.keyboard.press('Escape')

  await press(page, 'Settings')
  const [first, second] = others.map(({ name }) => name)
  await press(page, `Unblock ${first}`)
  await expect.poll(heard).toContain(`You have unblocked ${first}.`)
  await expect(page.getByRole('button', { name: `Unblock ${second}` })).toBeFocused()
  await page.keyboard.press('Enter')
  await expect.poll(heard).toContain(`You have unblocked ${second}.`)
  await expect(page.getByText('Blocked people')).toBeFocused()

  // It is still there after a reload, also when it was done from the chat.
  await page.keyboard.press('Escape')
  await press(page, /^People/)
  await page.getByRole('button', { name: second }).first().focus()
  await page.keyboard.press('Enter')
  await press(page, `Message ${second}`)
  await press(page, `Block ${second}`)
  await expect(page.getByRole('button', { name: `Unblock ${second}` })).toBeFocused()
  await expect.poll(heard).toContain(`You have blocked ${second}. Unblock them to write to them.`)
  await page.reload()
  await press(page, 'Settings')
  await expect(page.getByRole('button', { name: `Unblock ${second}` })).toBeVisible()
})

test('reporting a person and a message', async ({ enter }) => {
  const other = await enter('other')
  const { page, heard } = await enter('someone')
  const sent = `Your report about ${other.name} was sent to the admins.`

  await press(page, /^People/)
  await page.getByRole('button', { name: other.name }).first().focus()
  await page.keyboard.press('Enter')
  await press(page, `Report ${other.name}`)
  await expect(page.getByRole('dialog')).toBeVisible()
  await tabThrough(page, 'Report')
  // Escape only closes the dialog, and not the list behind it.
  await page.keyboard.press('Escape')
  await expect(page.getByRole('dialog')).toBeHidden()
  await expect(page.getByRole('button', { name: `Report ${other.name}` })).toBeFocused()
  await page.keyboard.press('Enter')
  await tabTo(page, 'radio', 'Harassment or bullying')
  await page.keyboard.press('ArrowDown')
  await expect(page.getByRole('radio', { name: 'Hate speech' })).toBeChecked()
  await tabTo(page, 'textbox', /^Note/)
  await page.keyboard.type('They follow me')
  await press(page, 'Send report')
  await expect.poll(heard).toContain(sent)
  await expect(page.getByRole('dialog').getByRole('button', { name: 'Close' })).toBeFocused()
  await page.keyboard.press('Enter')
  await expect(page.getByRole('button', { name: `Report ${other.name}` })).toBeFocused()
  await page.keyboard.press('Escape')

  await other.page.getByRole('button', { name: /^Chat/ }).click()
  await other.page.getByLabel('Your message').fill('Something rude')
  await other.page.getByLabel('Your message').press('Enter')
  await press(page, /^Chat/)
  await press(page, `Report the message of ${other.name}`)
  await tabTo(page, 'radio', 'Harassment or bullying')
  await page.keyboard.press('Space')
  await press(page, 'Send report')
  await expect.poll(async () => (await heard()).filter((text) => text === sent).length).toBe(2)

  // The button goes away with the message, so the focus moves on.
  await other.page.getByRole('button', { name: /^Delete your message/ }).click()
  await other.page.getByRole('button', { name: 'Delete for everyone' }).click()
  await expect(page.getByRole('log')).not.toContainText('Something rude')
  await page.keyboard.press('Escape')
  await expect(page.getByRole('dialog')).toBeHidden()
  await expectFocus(page, 'after closing a report about a message that is gone')
})

test('acting on a report and a person as an admin', async ({ enter, enterAsAdmin }) => {
  const others = [await enter('first'), await enter('second')]
  const [first, second] = others as [(typeof others)[0], (typeof others)[0]]
  for (const [{ page }, { name }] of [
    [first, second],
    [second, first],
  ] as const) {
    const report = { about: 'person', username: name, reason: 'spam', note: 'All day' }
    const sent = await page.context().request.post('/report', { data: report })
    expect(sent.status()).toBe(204)
  }
  const { page, heard } = await enterAsAdmin()
  await press(page, 'Admin tools')
  await expect(page.getByRole('article', { name: `Spam or scam: ${first.name}` })).toBeVisible()
  await tabThrough(page, 'Admin tools')

  // The report goes away with its button, so the focus moves on to the next one.
  const latest = page.getByRole('article', { name: `Spam or scam: ${first.name}` })
  await latest.getByLabel('Outcome').focus()
  await page.keyboard.type('Talked to them')
  await press(page, 'Close the report')
  const told = `You have recorded the outcome of the report about ${first.name}.`
  await expect.poll(heard).toContain(told)
  await expect(latest).toBeHidden()
  await expect(page.getByRole('heading', { name: `Spam or scam: ${second.name}` })).toBeFocused()

  await press(page, `Moderate ${second.name}`)
  await expect(page.getByRole('button', { name: 'Find a person' })).toBeFocused()
  await expect(page.getByRole('heading', { name: second.name, exact: true })).toBeVisible()
  await tabThrough(page, 'Tools for a person')
  await press(page, 'Remove from the lounge')
  await press(page, `Remove ${second.name} now`)
  await expect.poll(heard).toContain(`You have removed ${second.name} from the lounge.`)
  await expect(page.getByRole('heading', { name: second.name, exact: true })).toBeFocused()
  await expect(second.page.getByText(/^An admin has removed you/)).toBeFocused()
  await second.page.keyboard.press('Tab')
  await second.page.keyboard.press('Enter')
  await expect(map(second.page)).toBeFocused()

  // It also opens from the people list, and gives the focus back there.
  await page.keyboard.press('Escape')
  await expect(page.getByRole('button', { name: 'Admin tools' })).toBeFocused()
  await press(page, /^People/)
  await page.getByRole('button', { name: first.name }).first().focus()
  await page.keyboard.press('Enter')
  await press(page, `Moderate ${first.name}`)
  await press(page, `Mute ${first.name} for everyone`)
  await expect
    .poll(() => first.heard())
    .toContainEqual(expect.stringMatching(/^An admin has muted you for everyone until /))
  await first.page.keyboard.press('m')
  await expect(first.page.getByRole('button', { name: 'Muted by an admin' })).toBeVisible()
  await page.keyboard.press('Escape')
  await expect(page.getByRole('button', { name: `Moderate ${first.name}` })).toBeFocused()

  // Admins can delete what others have written.
  await first.page.getByRole('button', { name: /^Chat/ }).click()
  await first.page.getByLabel('Your message').fill('Something rude')
  await first.page.getByLabel('Your message').press('Enter')
  await page.keyboard.press('Escape')
  await press(page, /^Chat/)
  await press(page, `Delete the message of ${first.name}`)
  await press(page, 'Delete for everyone')
  await expect(first.page.getByRole('log').getByText('Something rude')).toBeHidden()
  await expectFocus(page, 'after deleting the message of someone else')
})

test('pointing and drawing on a share', async ({ enter }) => {
  const other = await enter('other')
  const user = await enter('someone')
  const { page } = user
  await walkTo(user, other)
  await other.page.getByRole('button', { name: 'Share screen or window' }).click()

  /** What the service hears about the share. */
  const sent: { action: string; at?: number[]; points?: number[][]; is_finished?: boolean }[] = []
  const board = await tabTo(page, 'application', `Point at the share of ${other.name}`)
  expect((await focused(page)).problems).toEqual([])
  await page.exposeFunction('noteSent', (text: string) => {
    const message = JSON.parse(text)
    if (message.type === 'mark') sent.push(message)
  })
  await page.evaluate(() => {
    const { send } = WebSocket.prototype
    WebSocket.prototype.send = function (data) {
      ;(window as unknown as { noteSent: (text: string) => void }).noteSent(String(data))
      return send.call(this, data)
    }
  })

  await page.keyboard.press('ArrowRight')
  await expect.poll(() => sent.at(-1)).toMatchObject({ action: 'point' })
  const [startX, startY] = sent.at(-1)!.at!
  await page.keyboard.press('Shift+ArrowRight')
  await expect.poll(() => sent.at(-1)!.at![0]! - startX!).toBeGreaterThan(100)
  expect(sent.at(-1)!.at![1]).toBe(startY)

  await page.keyboard.press('Space')
  for (let count = 0; count < 5; count++) await page.keyboard.press('Shift+ArrowDown')
  await page.keyboard.press('Space')
  await expect.poll(() => sent.some(({ is_finished }) => is_finished)).toBe(true)
  const points = sent.flatMap((message) => message.points ?? [])
  expect(points.length).toBeGreaterThan(4)
  expect(points.at(-1)![1]!).toBeGreaterThan(points[0]![1]!)

  await page.keyboard.press('Escape')
  await expect.poll(() => sent.at(-1)).toMatchObject({ action: 'point', at: null })
  await expect(board).toBeFocused()
  await page.keyboard.press('ArrowLeft')
  await expect.poll(() => sent.at(-1)!.at).not.toBeNull()
  await page.keyboard.press('Tab')
  await expect.poll(() => sent.at(-1)!.at).toBeNull()
})

test('typing in a list does not use the microphone', async ({ enter }) => {
  const { page } = await enter('someone')
  await press(page, 'Settings')
  await tabTo(page, 'combobox', 'Microphone')
  await page.keyboard.press('m')
  await page.keyboard.press('Escape')
  await page.keyboard.press('Escape')
  await expect(page.getByRole('button', { name: 'Unmute microphone' })).toBeVisible()
})
