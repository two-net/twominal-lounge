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
  // It fades in, and has other colors until then.
  await expect(page.getByRole('log').getByText('Hello')).toBeVisible()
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
  // Others can have written here before, in another test.
  const lounge = page.getByRole('log', { name: 'lounge chat' })
  await expect(lounge).toBeVisible()
  await expect(lounge.getByText('Loading…')).toBeHidden()
  await expect(lounge.getByText(other.name)).toBeHidden()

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

test('the admin tools', async ({ enter, enterAsAdmin }) => {
  const other = await enter('other')
  const reporter = await enter('reporter')
  const { page } = await enterAsAdmin()
  const text = `Something rude, <b>and long</b>, from ${other.name}. `.repeat(8).trim()
  await other.page.getByRole('button', { name: /^Chat/ }).click()
  await other.page.getByLabel('Your message').fill(text)
  await other.page.getByLabel('Your message').press('Enter')
  await reporter.page.getByRole('button', { name: /^Chat/ }).click()
  await reporter.page
    .getByRole('button', { name: `Report the message of ${other.name}` })
    .click()
  await reporter.page.getByLabel('Hate speech').check()
  await reporter.page.getByLabel('Note').fill('They do not stop')
  await reporter.page.getByRole('button', { name: 'Send report' }).click()
  await reporter.page.getByRole('button', { name: 'Close', exact: true }).click()
  await expect(reporter.page.getByRole('dialog')).toBeHidden()
  await expect(reporter.page.getByRole('button', { name: 'Admin tools' })).toBeHidden()

  await page.getByRole('button', { name: 'Admin tools' }).click()
  const dialog = page.getByRole('dialog', { name: 'Admin tools' })
  const report = dialog.getByRole('article', { name: `Hate speech: ${other.name}` })
  await expect(report.getByText(text)).toBeVisible()
  await expect(report.getByText('They do not stop')).toBeVisible()
  await report.getByRole('button', { name: 'Delete the message' }).click()
  await report.getByLabel('Outcome').fill('a'.repeat(501))
  await expect(report.getByText('This is 1 character too long.')).toBeVisible()
  await check(page, 'Admin tools, with an open report')
  await report.getByRole('button', { name: 'Delete for everyone' }).click()
  await expect(dialog.getByText('You have deleted the message for everyone.')).toBeVisible()
  for (const { page } of [other, reporter]) {
    await expect(page.getByRole('log').getByText(text)).toBeHidden()
  }
  // The copy stays.
  await expect(report.getByText(text)).toBeVisible()
  await report.getByLabel('Outcome').fill('Deleted the message')
  await report.getByRole('button', { name: 'Close the report' }).click()
  await expect(report).toBeHidden()
  await dialog.getByRole('button', { name: 'Done' }).click()
  await expect(report.getByLabel('Outcome')).toHaveValue('Deleted the message')
  await check(page, 'Admin tools, with a report that is done')

  await report.getByRole('button', { name: `Moderate ${other.name}` }).click()
  await expect(dialog.getByText('Cat with the name Miso')).toBeVisible()
  await dialog.getByRole('button', { name: 'Clear the name of the pet' }).click()
  await expect(dialog.getByText('Cat without a name')).toBeVisible()

  await other.page.getByRole('button', { name: 'Unmute microphone' }).click()
  await expect(other.page.getByRole('button', { name: 'Mute microphone' })).toBeVisible()
  await dialog.getByRole('button', { name: `Mute ${other.name} for everyone` }).click()
  await expect(dialog.getByText(`You have muted ${other.name} for everyone for 1 hour.`)).toBeVisible()
  await expect(other.page.getByText(/An admin has muted you for everyone until /)).toBeVisible()
  const microphone = other.page.getByRole('button', { name: 'Muted by an admin' })
  await microphone.click({ force: true })
  await expect(microphone).toBeVisible()
  await check(other.page, 'Muted by an admin')
  await dialog.getByRole('button', { name: 'Remove from the lounge' }).click()
  await check(page, 'Admin tools, for a person')
  await dialog.getByRole('button', { name: 'End the mute' }).click()
  await expect(other.page.getByText('You are not muted by an admin any more.')).toBeVisible()
  await expect(other.page.getByRole('button', { name: 'Unmute microphone' })).toBeVisible()

  // What was open is closed after something else is done.
  await dialog.getByRole('button', { name: 'Remove from the lounge' }).click()
  await dialog.getByRole('button', { name: `Remove ${other.name} now` }).click()
  await expect(other.page.getByText('An admin has removed you from the lounge.')).toBeVisible()
  await check(other.page, 'Removed by an admin')
  await other.page.getByRole('button', { name: 'Enter the lounge' }).click()
  await expect(map(other.page)).toBeVisible()

  await dialog.getByLabel('Ban for').selectOption('For good')
  await dialog.getByRole('button', { name: 'Ban', exact: true }).click()
  await dialog.getByRole('button', { name: `Ban ${other.name} for good` }).click()
  await expect(dialog.getByText('Banned for good')).toBeVisible()
  const banned = other.page.getByText('An admin has banned you from the lounge for good.')
  await expect(banned).toBeVisible()
  await check(other.page, 'Banned by an admin')
  await other.page.reload()
  await expect(banned).toBeVisible()
  await other.page.getByRole('button', { name: 'Delete account' }).click()
  await expect(other.page.getByRole('dialog', { name: 'Delete your account' })).toBeVisible()
  await other.page.getByRole('button', { name: 'Cancel' }).click()
  await dialog.getByRole('button', { name: 'End the ban' }).click()
  await expect(dialog.getByText(`${other.name} is not banned any more.`)).toBeVisible()
  await other.page.getByRole('button', { name: 'Try again' }).click()
  await expect(map(other.page)).toBeVisible()

  await dialog.getByLabel('Username').fill('nobody')
  await dialog.getByRole('button', { name: 'Find', exact: true }).click()
  await expect(dialog.getByRole('alert').filter({ hasText: /./ })).toBeVisible()
  await check(page, 'Admin tools, without anyone who has this name')
})

test('leaving while banned', async ({ enter, enterAsAdmin }) => {
  const [first, second] = [await enter('first'), await enter('second')]
  const { page } = await enterAsAdmin()
  for (const { name, page: other } of [first, second]) {
    const length = { minutes: 60 }
    const banned = await page.context().request.post('/admin/ban', { data: { username: name, length } })
    expect(banned.status()).toBe(204)
    await expect(other.getByText(/^An admin has banned you from the lounge until /)).toBeVisible()
  }
  await first.page.getByRole('button', { name: 'Sign out' }).click()
  await expect(first.page.getByRole('heading', { name: 'Sign in' })).toBeVisible()

  await second.page.getByRole('button', { name: 'Delete account' }).click()
  await second.page.getByLabel('Password').fill(PASSWORD)
  const dialog = second.page.getByRole('dialog')
  await dialog.getByRole('button', { name: 'Delete account' }).click()
  await expect(second.page.getByText(/^Your account is deleted/)).toBeVisible()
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
