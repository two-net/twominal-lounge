import { expect, map, test } from './lounge'

/** 20 Mbit/s in bytes per second, and the time until an answer begins to arrive. */
const SPEED = (20 * 1_000_000) / 8
const LATENCY_MS = 50

/** The most time from opening the page to standing in the lounge (PRF-4). */
const TARGET_MS = 5000

/** Counts the pictures of avatars and pets that are not drawn yet, see `web/src/sprites.ts`. */
function countPictures() {
  const pictures = { begun: 0, done: 0 }
  Object.assign(window, { pictures })
  const { decode } = HTMLImageElement.prototype
  HTMLImageElement.prototype.decode = async function () {
    pictures.begun++
    await decode.call(this)
    pictures.done++
  }
}

test('whoever is signed in is in the lounge within 5 seconds', async ({ newPage, signUp }) => {
  const page = await newPage()
  await signUp(page, 'someone')
  await page.addInitScript(() => localStorage.setItem('device_check', '"done"'))
  await page.addInitScript(countPictures)
  // The browser is new, so there is nothing in its cache.
  const network = await page.context().newCDPSession(page)
  await network.send('Network.enable')
  await network.send('Network.emulateNetworkConditions', {
    offline: false,
    latency: LATENCY_MS,
    downloadThroughput: SPEED,
    uploadThroughput: SPEED,
  })

  await page.goto('/', { waitUntil: 'commit' })
  await expect(map(page)).toBeVisible()
  await page.waitForFunction(() => {
    const { pictures } = window as unknown as { pictures: { begun: number; done: number } }
    return pictures.begun > 0 && pictures.done === pictures.begun
  })
  // This counts from the moment that the page was asked for.
  const passed = await page.evaluate(() => performance.now())
  console.log(`In the lounge after ${Math.round(passed)} ms`)
  expect(passed).toBeLessThan(TARGET_MS)
})
