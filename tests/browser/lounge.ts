import { randomBytes, randomInt } from 'node:crypto'
import { test as base, expect, type BrowserContext, type Page } from '@playwright/test'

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
  /** Opens a browser that nobody has used. */
  newPage: () => Promise<Page>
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
    await use(async () => {
      // Each network address can only create a few accounts. The proxy reports it like this.
      const address = `10.${randomInt(256)}.${randomInt(256)}.${randomInt(256)}`
      const context = await browser.newContext({
        baseURL,
        extraHTTPHeaders: { 'x-forwarded-for': address },
      })
      contexts.push(context)
      await context.addInitScript(shareCanvas)
      await context.addInitScript(listen)
      return context.newPage()
    })
    for (const context of contexts) await context.close()
  },

  enter: async ({ newPage, baseURL }, use) => {
    await use(async (label, lounge = baseURL!) => {
      const page = await newPage()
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
      return visit(page, name, lounge)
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

/** Stands in for the screen of the user, because browsers in tests cannot share a real one. */
function shareCanvas() {
  if (!navigator.mediaDevices) return
  navigator.mediaDevices.getDisplayMedia = async () => {
    const canvas = document.createElement('canvas')
    ;[canvas.width, canvas.height] = [1280, 720]
    const context = canvas.getContext('2d')!
    let count = 0
    setInterval(() => {
      context.fillStyle = '#f4f1ea'
      context.fillRect(0, 0, 1280, 720)
      context.fillStyle = '#333'
      context.fillRect(80, 80, 400 + (count++ % 10), 40)
    }, 100)
    return canvas.captureStream(10)
  }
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
