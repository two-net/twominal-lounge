import { expect, test } from './lounge'

/** Checks what screen readers announce by themselves (ACS-1). */

test('new direct messages, also from the same person and while a dialog is open', async ({
  enter,
}) => {
  const other = await enter('other')
  const { page, name, heard } = await enter('someone')
  await other.page.getByRole('button', { name: /^Chat/ }).click()
  await other.page.getByRole('button', { name: /^Direct/ }).click()
  await other.page.getByLabel(/^Write to someone/).fill(name)
  await other.page.getByRole('button', { name: 'Open chat' }).click()
  const write = async (text: string) => {
    await other.page.getByLabel('Your message').fill(text)
    await other.page.getByLabel('Your message').press('Enter')
  }

  await write('One')
  await expect.poll(heard).toContain(`New message from ${other.name}.`)
  await write('Two')
  await expect.poll(heard).toContain(`2 new messages from ${other.name}.`)
  for (const [index, dialog] of ['Settings', 'Change avatar', 'Delete account'].entries()) {
    await page.getByRole('button', { name: dialog }).click()
    await expect(page.getByRole('dialog')).toBeVisible()
    await write(dialog)
    await expect.poll(heard).toContain(`${index + 3} new messages from ${other.name}.`)
    await page.keyboard.press('Escape')
    await expect(page.getByRole('dialog')).toBeHidden()
  }
})

test('status changes', async ({ enter }) => {
  const other = await enter('other')
  const { page, name, heard } = await enter('someone')
  await page.getByRole('button', { name: 'Do not disturb' }).click()
  await expect.poll(heard).toContainEqual(expect.stringContaining('Do not disturb'))

  // Also while a dialog hides everything else. The status can change on another device, or here.
  await page.getByRole('button', { name: 'Settings' }).click()
  await page.context().request.post('/do-not-disturb', { data: { is_on: false } })
  await expect.poll(heard).toContainEqual(expect.stringContaining('Available'))
  await page.keyboard.press('Escape')

  // The one of the person in the chat that is open, but not those of everyone.
  await page.getByRole('button', { name: /^Chat/ }).click()
  await page.getByRole('button', { name: /^Direct/ }).click()
  await page.getByLabel(/^Write to someone/).fill(other.name)
  await page.getByRole('button', { name: 'Open chat' }).click()
  await expect(page.locator('#chat-hint')).toContainText(`${other.name} is in the lounge: Available.`)
  await other.page.getByRole('button', { name: 'Do not disturb' }).click()
  await expect
    .poll(heard)
    .toContainEqual(expect.stringMatching(new RegExp(`${other.name}.*Do not disturb`)))
  const others = (await other.heard()).filter((text) => text.includes(`${name} is in the lounge`))
  expect(others).toEqual([])
})

test('waiting for a key', async ({ enter }) => {
  const { page, heard } = await enter('someone')
  await page.getByRole('button', { name: 'Settings' }).click()
  await page.getByRole('button', { name: 'Wave' }).click()
  await expect.poll(heard).toContainEqual(expect.stringContaining('Press the new key'))
  await page.keyboard.press('F8')
  await expect.poll(heard).toContain('The key is now F8.')
})
