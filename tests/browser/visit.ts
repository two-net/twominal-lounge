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
    builder.forBrowser(Browser.FIREFOX).setFirefoxOptions(options.setBrowserVersion(version))
  } else {
    const fill = <Options extends chrome.Options | edge.Options>(options: Options) => {
      options.addArguments(
        '--headless=new',
        '--use-fake-device-for-media-stream',
        '--use-fake-ui-for-media-stream',
      )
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

/** Runs `look` in the page again and again until it finds something. */
async function waitFor<Found>(
  { name, driver }: User,
  what: string,
  look: (...args: any[]) => Found,
  ...args: unknown[]
): Promise<Found> {
  const end = Date.now() + PATIENCE_MS
  while (true) {
    const found = await driver.executeScript<Found>(look, ...args)
    if (found) return found
    if (Date.now() > end) {
      const text = await driver.executeScript<string>(() => document.body.innerText)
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
  await driver.findElement(By.id('username')).sendKeys(user.name)
  await driver.findElement(By.id('password')).sendKeys(PASSWORD)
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
  await user.driver.findElement(By.id('username')).sendKeys(user.name)
  await user.driver.findElement(By.id('password')).sendKeys(PASSWORD)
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
  await from.driver.findElement(By.css('#chat textarea, #chat input')).sendKeys(text, Key.ENTER)
  for (const user of [from, to]) {
    await waitFor(
      user,
      `the message "${text}"`,
      (text) => document.querySelector('[role="log"]')?.textContent!.includes(text),
      text,
    )
  }
}

/** Checks that someone gets the share of the other as large as it is, and with the right colors. */
async function seeShare(user: User, other: User) {
  await read(user, `Shared by ${other.name}\\.`)
  const selector = '[aria-label="Shares"] .large video'
  await watch(user, `the share of ${other.name}`, selector, 1280)
  const color = await waitFor(
    user,
    `anything but black in the share of ${other.name}`,
    (selector) => {
      const context = document.createElement('canvas').getContext('2d')!
      context.drawImage(document.querySelector<HTMLVideoElement>(selector)!, 0, 0, 300, 150)
      const [red, green, blue] = context.getImageData(150, 100, 1, 1).data
      return (red || green || blue) && [red!, green!, blue!]
    },
    selector,
  )
  // As in `screen.ts`, but videos never have exactly the same ones.
  const isClose = [0xf4, 0xf1, 0xea].every((value, part) => Math.abs(value - color[part]!) < 16)
  assert(isClose, `the share of ${other.name} has the color ${color} for ${user.name}`)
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
  // From every entrance, this leads around the plants and out of the range of voices.
  await walk(user, [Key.ARROW_LEFT, 3500], [Key.ARROW_UP, 2500])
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
    await from.driver.executeScript(shareCanvas)
    await click(from, '^Share screen or window$')
    await seeShare(to, from)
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
    assert.equal(previous, current - 1, 'this is not the previous version')
  }
} finally {
  encrypted?.close()
}
