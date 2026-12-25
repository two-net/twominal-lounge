import assert from 'node:assert/strict'
import { randomBytes } from 'node:crypto'
import { setTimeout as sleep } from 'node:timers/promises'
import { Browser, Builder, By, Key, type WebDriver, type WebElement } from 'selenium-webdriver'
import chrome from 'selenium-webdriver/chrome.js'
import edge from 'selenium-webdriver/edge.js'
import firefox from 'selenium-webdriver/firefox.js'
import safari from 'selenium-webdriver/safari.js'
import { encrypt } from './encrypt.ts'
import { shareCanvas } from './screen.ts'

/**
 * Signs in, walks, talks, turns on the camera, writes and shares a screen in the browsers that
 * people use, and not in those that Playwright brings along (PLT-2). `tests/browsers.rs` starts the
 * service and then this.
 *
 * `BROWSER` is `chrome`, `edge`, `firefox` or `safari`. The first three are checked in the current
 * version and in the one before, which Selenium downloads. Safari only comes with the system.
 */

type Name = 'chrome' | 'edge' | 'firefox' | 'safari'

/** Someone in the lounge, and the browser that they use. */
interface User {
  name: string
  driver: WebDriver
}

const PASSWORD = 'correct horse battery staple'

/** How long anything can take. */
const PATIENCE_MS = 20_000

/** What Chrome and Edge share: a tab with this title, in the same colors as in `screen.ts`. */
const TAB = 'Something to share'
const TAB_PAGE = `<!doctype html><title>${TAB}</title>
<body style="background: #f4f1ea; color: #333"><p></p>
<script>setInterval(() => (document.querySelector('p').textContent = Date.now()), 100)</script>`

const lounge = process.env.LOUNGE!

// Selenium would send statistics about its use otherwise.
process.env.SE_AVOID_STATS = 'true'

/** Opens a browser with a microphone and a camera that do not exist, and nobody has to allow. */
async function open(browser: Name, version: string): Promise<WebDriver> {
  // It has devices like these for every automated visit.
  if (browser === 'safari') {
    const options = new safari.Options()
    options.setAcceptInsecureCerts(true)
    return new Builder().forBrowser(Browser.SAFARI).setSafariOptions(options).build()
  }
  const builder = new Builder()
  if (browser === 'firefox') {
    const options = new firefox.Options()
      .addArguments('-headless')
      .setPreference('media.navigator.streams.fake', true)
      .setPreference('media.navigator.permission.disabled', true)
    options.setBrowserVersion(version)
    builder.forBrowser(Browser.FIREFOX).setFirefoxOptions(options)
  } else {
    const fill = <Options extends chrome.Options | edge.Options>(options: Options) => {
      options.addArguments(
        '--headless=new',
        '--use-fake-device-for-media-stream',
        `--auto-select-tab-capture-source-by-title=${TAB}`,
      )
      // There is also an argument for this, but then nobody can share a tab.
      options.setUserPreferences({
        'profile.default_content_setting_values.media_stream_mic': 1,
        'profile.default_content_setting_values.media_stream_camera': 1,
      })
      options.setBrowserVersion(version)
      return options
    }
    if (browser === 'edge') {
      builder.forBrowser(Browser.EDGE).setEdgeOptions(fill(new edge.Options()))
    } else {
      builder.forBrowser(Browser.CHROME).setChromeOptions(fill(new chrome.Options()))
    }
  }
  return builder.build()
}

async function versionOf(driver: WebDriver): Promise<string> {
  return (await driver.getCapabilities()).getBrowserVersion()!
}

type Nothing = 0 | false | null | undefined

/** Runs `look` in the page again and again until it finds something. */
async function waitFor<Found>(
  { name, driver }: User,
  what: string,
  look: (...args: any[]) => Found | Nothing,
  ...args: unknown[]
): Promise<Found> {
  const end = Date.now() + PATIENCE_MS
  while (true) {
    const found = await driver.executeScript<Found | Nothing>(look, ...args)
    if (found) return found
    if (Date.now() > end) {
      const text = await driver.executeScript<string>(() => {
        const videos = [...document.querySelectorAll('video')].map((video) => {
          const { ariaLabel, videoWidth, currentTime, readyState, paused } = video
          const tracks = (video.srcObject as MediaStream | null)?.getTracks() ?? []
          const states = tracks.map(({ readyState, muted }) => ({ readyState, muted }))
          return { ariaLabel, videoWidth, currentTime, readyState, paused, states }
        })
        const { visibilityState } = document
        return `${document.body.innerText}\n${JSON.stringify({ visibilityState, videos })}`
      })
      throw new Error(`${name} has waited too long for this: ${what}. The page says:\n${text}`)
    }
    await sleep(50)
  }
}

/** Waits for some text that shows on the page. */
async function read(user: User, pattern: string) {
  await waitFor(
    user,
    pattern,
    (pattern) => new RegExp(pattern).test(document.body.innerText),
    pattern,
  )
}

/** Clicks a button, by what screen readers call it. */
async function click(user: User, pattern: string) {
  const button = await waitFor(
    user,
    `the button ${pattern}`,
    (pattern) =>
      [...document.querySelectorAll('button')].find((button) => {
        const name = button.getAttribute('aria-label') ?? button.textContent!
        const isThere = button.checkVisibility() && button.ariaDisabled !== 'true'
        return isThere && new RegExp(pattern).test(name.replace(/\s+/g, ' ').trim())
      }),
    pattern,
  )
  await (button as unknown as WebElement).click()
}

/** Fills in a field, and checks that all of the text has arrived there. */
async function type({ name, driver }: User, selector: string, text: string): Promise<WebElement> {
  const field = await driver.findElement(By.css(selector))
  for (let attempt = 0; attempt < 3; attempt++) {
    await field.clear()
    await field.sendKeys(text)
    const value = await field.getProperty('value')
    if (value === text) return field
    console.log(`  (${name} has typed "${text}", and "${value}" has arrived)`)
  }
  throw new Error(`${name} cannot type into ${selector}`)
}

/** Waits until a video shows moving pictures that are at least this wide. */
async function watch(user: User, what: string, selector: string, width: number) {
  const time = await waitFor(
    user,
    `the first picture of ${what}`,
    (selector, width) => {
      const video = document.querySelector<HTMLVideoElement>(selector)
      return video && video.videoWidth >= width && video.currentTime
    },
    selector,
    width,
  )
  await waitFor(
    user,
    `more pictures of ${what}`,
    (selector, time) => document.querySelector<HTMLVideoElement>(selector)!.currentTime > time,
    selector,
    time,
  )
}

/** Creates an account in the app, and goes through all steps of the first visit. */
async function arrive(driver: WebDriver, label: string, address = lounge): Promise<User> {
  const user = { name: `${label}_${randomBytes(4).toString('hex')}`, driver }
  // The size does not have to be exact, and not every browser can do it.
  await driver.manage().window().setRect({ x: 0, y: 0, width: 1280, height: 900 })
  await driver.get(address)
  await click(user, '^Create an account$')
  await type(user, '#username', user.name)
  await type(user, '#password', PASSWORD)
  await click(user, '^Create account$')
  await click(user, '^I have saved it$')
  await click(user, '^Next$')
  await click(user, '^Skip$')
  await click(user, '^Test microphone$')
  await read(user, 'Your microphone works\\.')
  await click(user, '^Test camera$')
  await watch(user, 'the camera test', 'video[aria-label="Your camera"]', 1)
  await click(user, '^Enter the lounge$')
  await read(user, `Signed in as ${user.name}`)
  return user
}

async function signInAgain(user: User) {
  await click(user, '^Sign out$')
  await read(user, 'New here\\?')
  await type(user, '#username', user.name)
  await type(user, '#password', PASSWORD)
  await click(user, '^Sign in$')
  await read(user, `Signed in as ${user.name}`)
}

/** Walks to someone from the list of people, which connects the two. */
async function walkTo(user: User, other: User) {
  await click(user, '^People')
  await click(user, `^${other.name}`)
  await click(user, `^Walk to ${other.name}$`)
  await read(user, `You have reached ${other.name}\\.`)
  await click(user, '^Close ?the people list$')
  await read(user, `Connected to ${other.name}`)
  await read(other, `Connected to ${user.name}`)
}

/** Holds keys one after the other. Everyone takes 5 steps a second. */
async function walk({ driver }: User, ...ways: [key: string, ms: number][]) {
  await driver.executeScript(() => document.querySelector<HTMLElement>('.map')!.focus())
  for (const [key, ms] of ways) {
    await driver.actions().keyDown(key).pause(ms).keyUp(key).perform()
  }
}

/** Checks that someone hears the other, which is when the app shows that they speak. */
async function hear(user: User, other: User) {
  await waitFor(
    user,
    `the voice of ${other.name}`,
    (name) => {
      const tile = document.querySelector(`video[aria-label="Camera of ${name}"]`)?.closest('li')
      return !!tile?.querySelector('[aria-label="Speaking"]')
    },
    other.name,
  )
  const text = await user.driver.executeScript<string>(() => document.body.innerText)
  assert.doesNotMatch(text, /to hear others|interrupted/, `${user.name} does not hear anyone`)
}

async function write(from: User, to: User) {
  const text = `Hello ${to.name}`
  await (await type(from, '#chat textarea, #chat input', text)).sendKeys(Key.ENTER)
  for (const user of [from, to]) {
    await waitFor(
      user,
      `the message "${text}"`,
      (text) => document.querySelector('[role="log"]')?.textContent!.includes(text),
      text,
    )
  }
}

/**
 * Gets something ready to share, which the browser then takes without asking. Returns the color
 * that most of it has.
 */
async function prepareShare({ driver }: User): Promise<number[]> {
  const color = [0xf4, 0xf1, 0xea]
  const name = (await driver.getCapabilities()).getBrowserName()!.toLowerCase()
  // It has a gray screen for every automated visit, as it has a camera.
  if (name === 'safari') return [192, 192, 192]
  // Firefox always waits for someone who chooses, so it gets a stand-in. So does Chrome beside
  // Safari: macOS would ask whether it can record the screen, and take the focus from Safari.
  if (name === 'firefox' || browser === 'safari') {
    await driver.executeScript(shareCanvas)
    return color
  }
  const app = await driver.getWindowHandle()
  // In a window of its own, so that the lounge stays visible.
  await driver.switchTo().newWindow('window')
  // The picture is a little smaller, because some windows have a frame.
  await driver.manage().window().setRect({ x: 0, y: 0, width: 1400, height: 900 })
  await driver.get(`data:text/html,${encodeURIComponent(TAB_PAGE)}`)
  await driver.switchTo().window(app)
  return color
}

/**
 * Finds out which color a PNG of a share has near the bottom. All shares are empty there, and it is
 * between the bars that the app shows at the sides.
 */
async function readColor(png: string): Promise<number[]> {
  const bytes = Uint8Array.from(atob(png), (character) => character.charCodeAt(0))
  const image = await createImageBitmap(new Blob([bytes]))
  const context = new OffscreenCanvas(image.width, image.height).getContext('2d')!
  context.drawImage(image, 0, 0)
  const [x, y] = [Math.round(image.width * 0.35), Math.round(image.height * 0.9)]
  return [...context.getImageData(x, y, 1, 1).data].slice(0, 3)
}

/** Checks that someone sees the share of the other as large as it is, and in the right color. */
async function seeShare(user: User, other: User, expected: number[], chrome: WebDriver) {
  await read(user, `Shared by ${other.name}\\.`)
  const selector = '[aria-label="Shares"] .large video'
  await watch(user, `the share of ${other.name}`, selector, 1280)
  const video = await user.driver.findElement(By.css(selector))
  // Videos never have exactly the same colors.
  const isClose = (color: number[]) =>
    expected.every((value, part) => Math.abs(value - color[part]!) < 16)
  const end = Date.now() + PATIENCE_MS
  let color: number[]
  do {
    // Safari cannot read any picture on the Macs of GitHub, so Chrome does this for everyone.
    color = await chrome.executeScript(readColor, await video.takeScreenshot())
  } while (!isClose(color) && Date.now() < end)
  assert(isClose(color), `the share of ${other.name} has the color ${color} for ${user.name}`)
}

/** Goes through everything that has to work, in both directions. */
async function visit(driver: WebDriver, partner: WebDriver, address: string) {
  const step = (what: string) => console.log(`  ${what}`)
  const users = [
    await arrive(partner, 'partner'),
    await arrive(driver, 'visitor', address),
  ] as const
  const [other, user] = users
  step('Signed up, and tested the devices')
  await signInAgain(user)
  step('Signed in')

  await walkTo(user, other)
  // From every entrance, this leads around the plants and out of the range of voices. The computers
  // of GitHub are sometimes so slow that part of it gets lost.
  for (let attempt = 1; attempt <= 3; attempt++) {
    await walk(user, [Key.ARROW_LEFT, 3500], [Key.ARROW_UP, 2500])
    await sleep(1000)
    const text = await user.driver.executeScript<string>(() => document.body.innerText)
    if (text.includes('Connected to nobody')) break
    console.log(`  (${user.name} is still connected after walking away ${attempt} times)`)
  }
  for (const user of users) await read(user, 'Connected to nobody')
  await walkTo(user, other)
  step('Walked away with the keys and back with a click')

  for (const user of users) await click(user, '^Turn on camera$')
  await watch(user, 'the other camera', `video[aria-label="Camera of ${other.name}"]`, 1)
  await watch(other, 'the other camera', `video[aria-label="Camera of ${user.name}"]`, 1)
  step('Saw each other')

  for (const user of users) await click(user, '^Unmute microphone$')
  await hear(user, other)
  await hear(other, user)
  step('Heard each other')

  for (const user of users) await click(user, '^Chat')
  await write(user, other)
  await write(other, user)
  for (const user of users) await click(user, '^Close ?the chat$')
  step('Wrote to each other')

  for (const [from, to] of [users, [user, other]] as const) {
    const color = await prepareShare(from)
    await click(from, '^Share screen or window$')
    await seeShare(to, from, color, partner)
    await click(from, '^Stop sharing$')
  }
  step('Shared a screen with each other')
}

const browser = process.env.BROWSER as Name
const names: Name[] = ['chrome', 'edge', 'firefox', 'safari']
assert(names.includes(browser), `BROWSER has to be one of these: ${names.join(', ')}`)

// Up to version 26, Safari does not stay signed in on a page that is not encrypted.
const encrypted = browser === 'safari' ? await encrypt(lounge) : undefined
const address = encrypted?.address ?? lounge

/** Checks one version, and returns which one it was. */
async function check(version: string): Promise<string> {
  const drivers: WebDriver[] = []
  try {
    drivers.push(await open(browser, version))
    // Safari only opens for one automated visit at a time. This is also how most people meet: with
    // a different browser each.
    drivers.push(await open('chrome', 'stable'))
    const [driver, partner] = drivers as [WebDriver, WebDriver]
    const exact = await versionOf(driver)
    console.log(`${browser} ${exact}, with chrome ${await versionOf(partner)}`)
    await visit(driver, partner, address)
    return exact
  } finally {
    for (const driver of drivers) await driver.quit()
  }
}

try {
  const current = parseInt(await check('stable'))
  if (browser !== 'safari') {
    const previous = parseInt(await check(String(current - 1)))
    // On a Mac, Edge also updates the copies that Selenium has downloaded.
    const help = 'this is not the previous version, so delete ~/.cache/selenium and try again'
    assert.equal(previous, current - 1, help)
  }
} finally {
  encrypted?.close()
}
