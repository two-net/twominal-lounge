import { readFile } from 'node:fs/promises'
import type { Page } from '@playwright/test'
import { check } from './checks'
import { expect, test } from './lounge'

/**
 * Checks the pages that are part of the desktop app (ACS-1). They need no service, and nothing
 * from the app but what `desktop/src/pages.rs` puts into them.
 */

async function open(page: Page, name: string, attributes = '') {
  const file = new URL(`../../desktop/pages/${name}.html`, import.meta.url)
  const content = await readFile(file, 'utf8')
  await page.setContent(
    content.replace('<html', `<html ${attributes}`).replace('{version}', '1.2.3'),
  )
}

/** How many parts of the page move now. */
function moving(page: Page): Promise<number> {
  return page.evaluate(() => document.getAnimations().length)
}

test('the splash screen', async ({ newPage }) => {
  const page = await newPage()
  await open(page, 'splash')
  await expect(page.getByRole('heading', { name: 'Twominal Lounge' })).toBeVisible()
  await expect(page.getByText('Version 1.2.3')).toBeVisible()
  await page.evaluate("say('Connecting…')")
  await expect(page.getByRole('status')).toHaveText('Connecting…')
  await check(page, 'Splash screen')
})

test('the logo only stands still with reduced motion', async ({ newPage }) => {
  const page = await newPage()
  for (const [device, choice, count] of [
    ['no-preference', 'system', 2],
    ['no-preference', 'off', 2],
    ['no-preference', 'on', 0],
    ['reduce', 'system', 0],
    ['reduce', 'on', 0],
    // The user has set this by hand, so it counts more (ANI-5).
    ['reduce', 'off', 2],
  ] as const) {
    await page.emulateMedia({ reducedMotion: device })
    await open(page, 'splash', `data-reduced-motion="${choice}"`)
    expect(await moving(page), `${choice} on a device with ${device}`).toBe(count)
  }
})

test('both pages have the theme of the user, whatever the device says', async ({ newPage }) => {
  const page = await newPage()
  const background = () =>
    page.evaluate(() => getComputedStyle(document.documentElement).backgroundColor)
  for (const name of ['splash', 'unreachable']) {
    const seen: Record<string, string> = {}
    for (const device of ['light', 'dark'] as const) {
      await page.emulateMedia({ colorScheme: device })
      await open(page, name, 'data-theme="system"')
      seen[device] = await background()
    }
    expect(seen.light).not.toBe(seen.dark)
    for (const device of ['light', 'dark'] as const) {
      await page.emulateMedia({ colorScheme: device })
      for (const theme of ['light', 'dark'] as const) {
        await open(page, name, `data-theme="${theme}"`)
        expect(await background(), `${name}, ${theme} on ${device}`).toBe(seen[theme])
      }
    }
  }
})

test('trying again', async ({ newPage }) => {
  const page = await newPage()
  // Stands in for the app, which answers once the test says so.
  await page.addInitScript(() => {
    const commands: string[] = []
    const answers: ((isThere: boolean) => void)[] = []
    const invoke = (command: string) => {
      commands.push(command)
      return new Promise((resolve) => answers.push(resolve))
    }
    Object.assign(window, { __TAURI_INTERNALS__: { invoke }, commands, answers })
  })
  await page.goto('about:blank')
  await open(page, 'unreachable')
  const commands = () => page.evaluate('commands')
  expect(await commands()).toEqual(['finish_launch'])
  await expect(page.getByRole('status')).toHaveText('Cannot reach the lounge.')
  await check(page, 'Retry page')

  const button = page.getByRole('button', { name: 'Try again' })
  await button.focus()
  await page.keyboard.press('Enter')
  await expect(page.getByRole('status')).toHaveText('Connecting…')
  // Once is enough while it is on its way.
  await page.keyboard.press('Enter')
  expect(await commands()).toEqual(['finish_launch', 'try_again'])
  await check(page, 'Retry page, while it tries')

  await page.evaluate('answers[1](false)')
  await expect(page.getByRole('status')).toHaveText('Cannot reach the lounge.')
  await expect(button).toBeFocused()
  await page.keyboard.press('Enter')
  expect(await commands()).toEqual(['finish_launch', 'try_again', 'try_again'])
})
