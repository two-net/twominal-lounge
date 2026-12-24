import { check } from './checks'
import {
  expect,
  FULL_LOUNGE,
  map,
  newName,
  PASSWORD,
  test,
  walkIntoRoom,
  walkTo,
} from './lounge'

/** Checks every page and panel around the map (ACS-1). */

test('signing in', async ({ newPage }) => {
  const page = await newPage()
  await page.goto('/')
  await expect(page.getByRole('heading', { name: 'Sign in' })).toBeVisible()
  await check(page, 'Sign in')

  await page.getByLabel('Username').fill('nobody')
  await page.getByLabel('Password').fill(PASSWORD)
  await page.getByRole('button', { name: 'Sign in' }).click()
  await expect(page.getByRole('alert')).not.toBeEmpty()
  await check(page, 'Sign in, after a problem')

  await page.getByRole('button', { name: 'Use your recovery code' }).click()
  await check(page, 'Set a new password')
})

test('the first visit', async ({ newPage }) => {
  const page = await newPage()
  await page.goto('/')
  await page.getByRole('button', { name: 'Create an account' }).click()
  await check(page, 'Create an account')

  await page.getByLabel('Username').fill(newName('new'))
  await page.getByLabel('Password').fill(PASSWORD)
  await page.getByRole('button', { name: 'Create account' }).click()
  await expect(page.getByRole('heading', { name: 'Save your recovery code' })).toBeVisible()
  await page.getByRole('button', { name: 'Copy' }).click()
  await check(page, 'Recovery code')

  await page.getByRole('button', { name: 'I have saved it' }).click()
  await expect(page.getByRole('heading', { name: 'Choose your avatar' })).toBeVisible()
  await check(page, 'Avatar')

  await page.getByRole('button', { name: 'Next' }).click()
  await page.getByLabel('Hedgehog').check()
  await page.getByLabel(/^Name of your hedgehog/).fill('A name that is far too long')
  await check(page, 'Pet')

  await page.getByRole('button', { name: 'Skip' }).click()
  await expect(page.getByRole('heading', { name: /^Check your microphone/ })).toBeVisible()
  await page.getByRole('button', { name: 'Test microphone' }).click()
  await page.getByRole('button', { name: 'Test camera' }).click()
  await expect(page.getByRole('meter')).toBeVisible()
  await expect(page.getByLabel('Your camera')).toBeVisible()
  await check(page, 'Device check')
})

test('waiting in line', async ({ enter }) => {
  await enter('first', FULL_LOUNGE)
  const { page } = await enter('second', FULL_LOUNGE)
  await expect(page.getByText('You are first in line.')).toBeVisible()
  await check(page, 'In line')
  await page.getByRole('button', { name: 'Leave the line' }).click()
  await check(page, 'Left the line')
})

test('losing the visit', async ({ enter }) => {
  const { page } = await enter('twice')
  const second = await page.context().newPage()
  await second.goto('/')
  await expect(map(second)).toBeVisible()
  await expect(page.getByRole('button', { name: 'Enter here' })).toBeVisible()
  await check(page, 'Entered elsewhere')

  await second.routeWebSocket('/live', (socket) => socket.close())
  await second.reload()
  await expect(second.getByRole('button', { name: 'Try again' })).toBeVisible()
  await check(second, 'Disconnected')
})

test('the lounge and the people list', async ({ enter }) => {
  const other = await enter('other')
  const { page } = await enter('someone')
  await check(page, 'Lounge')

  await page.getByRole('button', { name: 'Do not disturb' }).click()
  await page.getByRole('button', { name: /^People/ }).click()
  await page.getByRole('button', { name: other.name }).click()
  await check(page, 'People list')

  await page.getByLabel('Find by name').fill('nobody has this name')
  await check(page, 'People list, with nobody in it')
})

test('the chat', async ({ enter }) => {
  const other = await enter('other')
  const { page, name } = await enter('someone')
  await page.getByRole('button', { name: /^Chat/ }).click()
  const field = page.getByLabel('Your message')
  await field.fill('Look at https://example.com/a/long/address/that/does/not/fit/on/one/line')
  await field.press('Enter')
  await page.getByRole('button', { name: /^Delete your message/ }).click()
  await expect(page.getByRole('button', { name: 'Delete for everyone' })).toBeVisible()
  await field.fill('a'.repeat(501))
  await check(page, 'Lounge chat')

  await page.getByRole('button', { name: 'Nearby' }).click()
  await check(page, 'Nearby chat')

  await page.getByRole('button', { name: /^Direct/ }).click()
  await check(page, 'Direct chats, before the first one')

  await page.getByLabel(/^Write to someone/).fill(other.name)
  await page.getByRole('button', { name: 'Open chat' }).click()
  await page.getByLabel('Your message').fill('Hello')
  await page.getByLabel('Your message').press('Enter')
  await check(page, 'Direct chat')

  await expect(other.page.getByText('(1 unread)')).toBeVisible()
  await other.page.getByRole('button', { name: /^Chat/ }).click()
  await other.page.getByRole('button', { name: /^Direct/ }).click()
  await expect(other.page.getByRole('button', { name: `${name} 1 unread` })).toBeVisible()
  await check(other.page, 'Direct chats')
})

test('blocking someone', async ({ enter }) => {
  const other = await enter('other')
  const user = await enter('someone')
  const { page } = user
  const write = async ({ page }: typeof user, text: string) => {
    await page.getByLabel('Your message').fill(text)
    await page.getByLabel('Your message').press('Enter')
  }
  await walkTo(user, other)
  await other.page.getByRole('button', { name: /^Chat/ }).click()
  await write(other, 'Before')

  await page.getByRole('button', { name: /^People/ }).click()
  await page.getByRole('button', { name: other.name }).first().click()
  await page.getByRole('button', { name: `Block ${other.name}` }).click()
  await expect(page.getByText(`You have blocked ${other.name}, who is not told.`)).toBeVisible()
  await expect(page.getByRole('button', { name: `Unblock ${other.name}` })).toBeFocused()
  for (const { page } of [user, other]) {
    await expect(page.getByText('Connected to nobody', { exact: true })).toBeVisible()
  }
  await check(page, 'People list, with someone who is blocked')

  // The one who is blocked goes on as before.
  await write(other, 'After')
  await expect(other.page.getByRole('log').getByText('After')).toBeVisible()
  await other.page.getByRole('button', { name: /^Direct/ }).click()
  await other.page.getByLabel(/^Write to someone/).fill(user.name)
  await other.page.getByRole('button', { name: 'Open chat' }).click()
  await write(other, 'Can you read this?')
  await expect(other.page.getByRole('log').getByText('Can you read this?')).toBeVisible()
  await expect(other.page.getByText(`${user.name} is in the lounge: Available.`).last()).toBeVisible()

  await page.getByRole('button', { name: `Message ${other.name}` }).click()
  await page.getByLabel('Your message').fill('Hello')
  await expect(page.getByRole('button', { name: 'Send' })).toBeDisabled()
  await expect(page.getByText('There are no messages yet.')).toBeVisible()
  await check(page, 'Direct chat with someone who is blocked')
  await page.getByRole('button', { name: 'Lounge', exact: true }).click()
  await expect(page.getByText('There are no messages yet.')).toBeVisible()

  await page.getByRole('button', { name: 'Settings' }).click()
  await check(page, 'Settings, with someone who is blocked')
  await page.getByRole('button', { name: `Unblock ${other.name}` }).click()
  await expect(page.getByText('You have not blocked anyone.')).toBeVisible()
  await page.keyboard.press('Escape')
  await expect(page.getByRole('log').getByText('After')).toBeVisible()
  await expect(page.getByText(`Connected to ${other.name}`, { exact: true })).toBeVisible()
})

test('reporting someone', async ({ enter }) => {
  const other = await enter('other')
  const { page } = await enter('someone')
  await other.page.getByRole('button', { name: /^Chat/ }).click()
  await other.page.getByLabel('Your message').fill('Something rude, <b>and long</b>. '.repeat(15))
  await other.page.getByLabel('Your message').press('Enter')

  await page.getByRole('button', { name: /^People/ }).click()
  await page.getByRole('button', { name: other.name }).first().click()
  await page.getByRole('button', { name: `Report ${other.name}` }).click()
  const dialog = page.getByRole('dialog', { name: `Report ${other.name}` })
  await dialog.getByLabel('Note').fill('a'.repeat(501))
  await expect(dialog.getByText('This is 1 character too long.')).toBeVisible()
  await check(page, 'Report of a person')
  await dialog.getByLabel('Note').fill('')

  // Nothing is sent without a reason.
  await dialog.getByRole('button', { name: 'Send report' }).click()
  await expect(dialog.getByLabel('Harassment or bullying')).toBeFocused()
  await dialog.getByLabel('Spam or scam').check()
  await dialog.getByRole('button', { name: 'Send report' }).click()
  await expect(dialog.getByText(`Your report about ${other.name} was sent to the admins.`)).toBeVisible()
  await check(page, 'Report, after sending')
  await dialog.getByRole('button', { name: 'Close' }).click()
  await expect(dialog).toBeHidden()

  await page.getByRole('button', { name: /^Chat/ }).click()
  await check(page, 'Lounge chat, with a message of someone else')
  const button = page.getByRole('button', { name: `Report the message of ${other.name}` })
  const onMessage = page.getByRole('dialog', { name: `Report a message of ${other.name}` })
  for (let count = 0; count < 4; count++) {
    await button.click()
    await expect(onMessage.getByText('<b>and long</b>')).toBeVisible()
    if (!count) await check(page, 'Report of a message')
    await onMessage.getByLabel('Hate speech').check()
    await onMessage.getByRole('button', { name: 'Send report' }).click()
    await onMessage.getByRole('button', { name: 'Close' }).click()
  }

  // The sixth one is refused, and nothing that the user has entered is lost.
  await button.click()
  await onMessage.getByLabel('Something else').check()
  await onMessage.getByLabel('Note').fill('They do not stop')
  await onMessage.getByRole('button', { name: 'Send report' }).click()
  await expect(onMessage.getByRole('alert')).toHaveText(/^You have sent 5 reports within an hour/)
  await expect(onMessage.getByLabel('Something else')).toBeChecked()
  await expect(onMessage.getByLabel('Note')).toHaveValue('They do not stop')
  await check(page, 'Report, after too many')
})

test('the dialogs', async ({ enter }) => {
  const { page } = await enter('someone')
  await page.getByRole('button', { name: 'Settings' }).click()
  await page.getByRole('button', { name: 'Test microphone' }).click()
  await page.getByRole('button', { name: 'Wave' }).click()
  await page.keyboard.press('w')
  await expect(page.getByText(/already has a job/)).toBeVisible()
  await check(page, 'Settings')
  await page.getByRole('button', { name: 'Close' }).click()

  for (const name of ['Change avatar', 'Change pet', 'Delete account']) {
    await page.getByRole('button', { name }).click()
    await expect(page.getByRole('dialog')).toBeVisible()
    await check(page, name)
    await page.getByRole('button', { name: 'Cancel' }).click()
  }
})

test('shares and cameras', async ({ enter }) => {
  const other = await enter('other')
  const user = await enter('someone')
  const { page } = user
  await walkTo(user, other)
  for (const { page } of [user, other]) {
    await page.getByRole('button', { name: 'Turn on camera' }).click()
    await page.getByRole('button', { name: 'Share screen or window' }).click()
  }
  await expect(page.getByRole('button', { name: `Show the share of ${other.name} large` })).toBeVisible()
  await expect(page.getByLabel(`Camera of ${other.name}`)).toBeVisible()
  await check(page, 'Shares and cameras')
})

test('a meeting room', async ({ enter }) => {
  const user = await enter('someone')
  await walkIntoRoom(user)
  await user.page.getByRole('button', { name: 'Lock the room' }).click()
  await expect(user.page.getByRole('button', { name: 'Unlock the room' })).toBeVisible()
  await check(user.page, 'Meeting room')
})
