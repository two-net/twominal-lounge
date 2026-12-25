import { execFileSync } from 'node:child_process'
import { setTimeout as sleep } from 'node:timers/promises'
import { Browser, Builder } from 'selenium-webdriver'
import chrome from 'selenium-webdriver/chrome.js'

/**
 * Lets Chrome use the local network on a Mac of GitHub, where nobody is there to allow it. macOS
 * asks as soon as Chrome connects to anyone. In the middle of a visit, this would take the focus
 * from Safari, which then does not get any clicks. `.github/workflows/browsers.yml` starts this.
 */

/** How long macOS can take to ask. */
const PATIENCE_MS = 60_000

/** Connects a page to itself, which is enough for the question. */
async function connect() {
  const [one, two] = [new RTCPeerConnection(), new RTCPeerConnection()]
  one.onicecandidate = ({ candidate }) => two.addIceCandidate(candidate)
  two.onicecandidate = ({ candidate }) => one.addIceCandidate(candidate)
  one.createDataChannel('')
  await one.setLocalDescription()
  await two.setRemoteDescription(one.localDescription!)
  await two.setLocalDescription()
  await one.setRemoteDescription(two.localDescription!)
}

/** Clicks on "Allow". Returns whether there was a question. */
function allow(): boolean {
  const script = `tell application "System Events" to tell process "UserNotificationCenter"
    click button "Allow" of window 1
  end tell`
  try {
    execFileSync('osascript', ['-e', script], { stdio: 'ignore' })
    return true
  } catch {
    return false
  }
}

process.env.SE_AVOID_STATS = 'true'
const options = new chrome.Options()
options.addArguments('--headless=new')
// It has to be opened in the same way as in `visit.ts`, or macOS takes it for another app.
const driver = await new Builder().forBrowser(Browser.CHROME).setChromeOptions(options).build()
try {
  await driver.executeScript(connect)
  const end = Date.now() + PATIENCE_MS
  while (!allow()) {
    if (Date.now() > end) throw new Error('macOS has not asked about the local network')
    await sleep(1000)
  }
} finally {
  await driver.quit()
}
