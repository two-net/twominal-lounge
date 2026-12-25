import { randomBytes, randomInt } from 'node:crypto'
import {
  test as base,
  expect,
  type BrowserContext,
  type BrowserContextOptions,
  type Page,
} from '@playwright/test'
import { shareCanvas } from './screen.ts'

export { expect }

export const PASSWORD = 'correct horse battery staple'

/** The admin of each lounge but the full one. `tests/accessibility.rs` has signed them up. */
const ADMIN = 'the_admin'

/** The one where only one person fits in. */
export const FULL_LOUNGE = process.env.FULL_LOUNGE!

/** Someone in the lounge, and the browser that they use. */
export interface User {
  name: string
  page: Page
  /** The tile where they have arrived. */
  start: { x: number; y: number }
  /** Everything that a screen reader would have announced by itself so far. */
  heard: () => Promise<string[]>
}

/** What each test can use. */
interface Tools {
  /** Opens a browser that nobody has used, on a computer unless the options say something else. */
  newPage: (options?: BrowserContextOptions) => Promise<Page>
  /** Creates an account that can enter the lounge, and signs in the browser of a page. */
  signUp: (page: Page, label: string, lounge?: string) => Promise<string>
  /** Creates an account, and enters the lounge with it. */
  enter: (name: string, lounge?: string) => Promise<User>
  /** Enters the lounge as its admin. */
  enterAsAdmin: () => Promise<User>
}

export const test = base.extend<Tools>({
  baseURL: async ({}, use, { parallelIndex }) => {
    await use(process.env.LOUNGES!.split(' ')[parallelIndex])
  },

  newPage: async ({ browser, baseURL }, use) => {
    const contexts: BrowserContext[] = []
    await use(async (options) => {
      // Each network address can only create a few accounts. The proxy reports it like this.
      const address = `10.${randomInt(256)}.${randomInt(256)}.${randomInt(256)}`
      const context = await browser.newContext({
        baseURL,
        extraHTTPHeaders: { 'x-forwarded-for': address },
        ...options,
      })
      contexts.push(context)
      await context.addInitScript(shareCanvas)
      await context.addInitScript(listen)
      return context.newPage()
    })
    for (const context of contexts) await context.close()
  },

  signUp: async ({ baseURL }, use) => {
    await use(async (page, label, lounge = baseURL!) => {
      const name = newName(label)
      const { request } = page.context()
      const signedUp = await request.post(`${lounge}/sign-up`, {
        data: { username: name, password: PASSWORD },
      })
      expect(signedUp.status()).toBe(200)
      const look = {
        skin: 'tan',
        hair: 'bob',
        hair_color: 'pink',
        outfit: 'hoodie',
        outfit_color: 'blue',
      }
      const chosen = await request.post(`${lounge}/appearance`, {
        data: { look, pet: { kind: 'cat', name: 'Miso' } },
      })
      expect(chosen.status()).toBe(204)
      return name
    })
  },

  enter: async ({ newPage, signUp, baseURL }, use) => {
    await use(async (label, lounge = baseURL!) => {
      const page = await newPage()
      return visit(page, await signUp(page, label, lounge), lounge)
    })
  },

  enterAsAdmin: async ({ newPage, baseURL }, use) => {
    await use(async () => {
      const page = await newPage()
      const signedIn = await page.context().request.post(`${baseURL}/sign-in`, {
        data: { username: ADMIN, password: PASSWORD },
      })
      expect(signedIn.status()).toBe(200)
      return visit(page, ADMIN, baseURL!)
    })
  },
})

/** Opens the lounge with a page that is signed in. */
async function visit(page: Page, name: string, lounge: string): Promise<User> {
  await page.addInitScript(() => localStorage.setItem('device_check', '"done"'))
  const start = new Promise<User['start']>((resolve) => {
    page.on('websocket', (socket) => {
      socket.on('framereceived', ({ payload }) => {
        const message = JSON.parse(String(payload))
        if (message.type !== 'welcome') return
        resolve(message.people.find((one: { username: string }) => one.username === name))
      })
    })
  })
  await page.goto(lounge)
  const heard = () => page.evaluate(() => (window as unknown as { heard: string[] }).heard)
  // Whoever has to wait in line does not arrive anywhere yet.
  const isThere = map(page)
  await expect(isThere.or(page.getByRole('button', { name: 'Leave the line' }))).toBeVisible()
  return { name, page, heard, start: (await isThere.isVisible()) ? await start : { x: 0, y: 0 } }
}

/** A username that no other test has. */
export function newName(label: string): string {
  return `${label}_${randomBytes(4).toString('hex')}`
}

export function map(page: Page) {
  return page.getByRole('application', { name: /^Map/ })
}

/** Walks next to someone, which connects the two. */
export async function walkTo({ page }: User, other: User) {
  await page.getByRole('button', { name: /^People/ }).click()
  await page.getByRole('button', { name: other.name }).first().click()
  await page.getByRole('button', { name: `Walk to ${other.name}` }).click()
  await expect(page.getByText(`You have reached ${other.name}.`)).toBeVisible({ timeout: 15_000 })
  await expect(page.getByText(/^Connected to .*_/)).toBeVisible()
  await page.getByRole('button', { name: /^Close the people list/ }).click()
}

/** Walks into the nearest meeting room below the entrance. */
export async function walkIntoRoom({ page, start }: User) {
  const box = (await map(page).boundingBox())!
  const [across, down] = [box.width / 48, box.height / 48]
  // As `follow` in `Lounge.svelte`. The map has 56 × 36 tiles.
  const left = Math.min(Math.max(start.x + 0.5 - across / 2, 0), 56 - across)
  const top = Math.min(Math.max(start.y + 0.5 - down / 2, 0), 36 - down)
  const goal = { x: start.x < 28 ? 16 : 39, y: 29 }
  await map(page).click({
    position: { x: (goal.x + 0.5 - left) * 48, y: (goal.y + 0.5 - top) * 48 },
  })
  await expect(page.getByRole('button', { name: 'Lock the room' })).toBeVisible({ timeout: 15_000 })
}

/** Waits until nothing in the interface moves any more. */
export async function settle(page: Page) {
  await page.evaluate(async () => {
    await new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)))
    const once = document.getAnimations().filter((animation) => {
      return animation.effect?.getComputedTiming().iterations !== Infinity
    })
    await Promise.allSettled(once.map((animation) => animation.finished))
  })
}

/**
 * Writes down what a screen reader would announce by itself: changes in a live region that was
 * there before, unless a dialog hides it.
 */
function listen() {
  const heard: string[] = []
  Object.assign(window, { heard })
  const regions = '[role="status"], [role="alert"], [role="log"], [aria-live]'
  new MutationObserver((changes) => {
    const changed = new Set<Element>()
    for (const { target } of changes) {
      const element = target instanceof Element ? target : target.parentElement
      const region = element?.closest(regions)
      if (region?.isConnected) changed.add(region)
    }
    const dialog = document.querySelector('dialog:modal')
    for (const region of changed) {
      const text = region.textContent!.replace(/\s+/g, ' ').trim()
      if (text && (!dialog || dialog.contains(region))) heard.push(text)
    }
  }).observe(document, { subtree: true, childList: true, characterData: true })
}
