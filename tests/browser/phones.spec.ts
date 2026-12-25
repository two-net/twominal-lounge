import { devices, type BrowserContextOptions } from '@playwright/test'
import { check } from './checks'
import { expect, map, test } from './lounge'

/** Checks that phones and tablets say why the lounge does not open there (PLT-4). */

const SAFARI = 'AppleWebKit/605.1.15 (KHTML, like Gecko) Version/27.2 Safari/605.1.15'
const CHROME = 'AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Safari/537.36'

const tablet = { viewport: { width: 834, height: 1194 }, isMobile: true, hasTouch: true }

const mobile: Record<string, BrowserContextOptions> = {
  'an iPhone': devices['iPhone 15'],
  'an Android phone': devices['Pixel 7'],
  'an Android tablet': devices['Galaxy Tab S9'],
  'an iPad': devices['iPad Pro 11'],
  // As they are unless the user has changed it
  'an iPad that asks for pages for computers': {
    ...tablet,
    userAgent: `Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) ${SAFARI}`,
  },
  'an Android tablet that asks for pages for computers': {
    ...tablet,
    userAgent: `Mozilla/5.0 (X11; Linux x86_64) ${CHROME}`,
  },
}

const computers: Record<string, BrowserContextOptions> = {
  'a Mac': { userAgent: `Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) ${SAFARI}` },
  'a computer with Linux': { userAgent: `Mozilla/5.0 (X11; Linux x86_64) ${CHROME}` },
  'a computer with Windows and a touch screen': {
    hasTouch: true,
    userAgent: `Mozilla/5.0 (Windows NT 10.0; Win64; x64) ${CHROME}`,
  },
}

for (const [name, options] of Object.entries(mobile)) {
  test(`${name} says that the lounge needs a computer`, async ({ newPage, signUp, baseURL }) => {
    const page = await newPage(options)
    // Whoever is signed in keeps the visit on their computer.
    await signUp(page, 'phone')
    let hasConnected = false
    page.on('websocket', () => (hasConnected = true))
    await page.goto('/')
    await expect(page.getByRole('heading', { name: 'Twominal Lounge' })).toBeVisible()
    await expect(page.getByText('The lounge needs a computer.')).toBeVisible()
    await expect(page.getByText(new URL(baseURL!).host)).toBeVisible()

    // Readable without zooming
    const { size, scale, isTooWide } = await page.evaluate(() => ({
      size: parseFloat(getComputedStyle(document.querySelector('#needs-computer p')!).fontSize),
      scale: visualViewport!.scale,
      isTooWide: document.documentElement.scrollWidth > innerWidth,
    }))
    expect(size).toBeGreaterThanOrEqual(16)
    expect(scale).toBe(1)
    expect(isTooWide).toBe(false)
    await check(page, name)

    await expect(page.getByRole('main')).toHaveCount(1)
    expect(hasConnected).toBe(false)
  })
}

for (const [name, options] of Object.entries(computers)) {
  test(`${name} opens the lounge`, async ({ newPage, signUp }) => {
    const page = await newPage(options)
    await signUp(page, 'computer')
    await page.addInitScript(() => localStorage.setItem('device_check', '"done"'))
    await page.goto('/')
    await expect(map(page)).toBeVisible()
    await expect(page.getByText('The lounge needs a computer.')).toBeHidden()
  })
}
