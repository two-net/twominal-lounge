import { AxeBuilder } from '@axe-core/playwright'
import type { Page } from '@playwright/test'
import { expect, settle } from './lounge'

/** Everything that WCAG 2.2 asks for at the levels A and AA, as far as a program can tell. */
const LEVELS = ['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22a', 'wcag22aa']

/** Checks what is on the page now, in both themes and in a small window (ACS-1). */
export async function check(page: Page, what: string) {
  // Tab would stop at them in Firefox, and there is nothing to do there.
  await expect.soft(page.locator('video:not([tabindex="-1"])'), what).toHaveCount(0)

  for (const colorScheme of ['dark', 'light'] as const) {
    await page.emulateMedia({ colorScheme })
    await settle(page)
    const { violations } = await new AxeBuilder({ page }).withTags(LEVELS).analyze()
    const problems = violations.flatMap(({ id, help, nodes }) =>
      nodes.map(({ html, failureSummary }) => `${id}: ${help}\n${html}\n${failureSummary}`),
    )
    expect.soft(problems, `${what}, ${colorScheme}`).toEqual([])
  }

  // Twice the space between letters and lines, as some people need it to read (1.4.12)
  const spacing = await page.addStyleTag({
    content: `* {
      line-height: 1.5 !important;
      letter-spacing: 0.12em !important;
      word-spacing: 0.16em !important;
    }`,
  })
  expect.soft(await cutOff(page), `${what}, with more space in the text`).toEqual([])
  await spacing.evaluate((style) => (style as Element).remove())

  // A window with 1280 × 1024 pixels at a zoom of 400% (1.4.10)
  const size = page.viewportSize()!
  await page.setViewportSize({ width: 320, height: 256 })
  await settle(page)
  expect.soft(await cutOff(page), `${what}, at 320 pixels`).toEqual([])
  const ground = page.locator('.map')
  if (await ground.count()) {
    const height = await ground.evaluate((element) => element.clientHeight)
    expect.soft(height, `${what}, the map at 320 pixels`).toBeGreaterThan(200)
  }
  await page.setViewportSize(size)
  await settle(page)
}

/** Everything that the user cannot see all of without scrolling sideways. */
async function cutOff(page: Page): Promise<string[]> {
  return page.evaluate(() => {
    const problems: string[] = []
    const root = document.querySelector('dialog:modal') ?? document.body
    for (const element of root.querySelectorAll<HTMLElement>('*')) {
      // The map can always move, and pictures have no text.
      if (element.closest('.map, .for-screen-readers, svg, canvas, video, script, style')) continue
      if (!element.checkVisibility({ visibilityProperty: true })) continue
      const name = `<${element.localName} class="${element.className}"> ${element.textContent!.trim().slice(0, 40)}`
      const { left, right, width } = element.getBoundingClientRect()
      if (width && (left < -1 || right > innerWidth + 1)) problems.push(`outside: ${name}`)
      const { overflowX } = getComputedStyle(element)
      // Fields scroll by themselves while the user types.
      if (overflowX === 'visible' || element.matches('input, select, textarea')) continue
      if (element.scrollWidth > element.clientWidth + 1) problems.push(`cut off: ${name}`)
    }
    return problems
  })
}

/** What has the focus now, and what is wrong with how it shows. */
export async function focused(page: Page): Promise<{ name: string; problems: string[] }> {
  await settle(page)
  return page.evaluate(() => {
    const element = document.activeElement as HTMLElement
    if (!element || element === document.body) return { name: '', problems: ['nothing has the focus'] }
    const label = element.getAttribute('aria-label') ?? element.closest('label')?.textContent
    const text = (label ?? element.textContent!).replace(/\s+/g, ' ').trim().slice(0, 60)
    const name = `${element.localName} ${element.id || (element as HTMLInputElement).value || ''} ${text}`
    const problems: string[] = []

    /** What a color looks like, from 0 to 1 for each part. */
    const context = new OffscreenCanvas(1, 1).getContext('2d', { willReadFrequently: true })!
    const parts = (color: string) => {
      context.clearRect(0, 0, 1, 1)
      context.fillStyle = color
      context.fillRect(0, 0, 1, 1)
      return [...context.getImageData(0, 0, 1, 1).data].map((value) => value / 255)
    }
    const light = (color: string) => {
      const [r, g, b] = parts(color).map((value) =>
        value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4,
      ) as [number, number, number]
      return 0.2126 * r + 0.7152 * g + 0.0722 * b
    }
    const contrast = (one: string, other: string) => {
      const [less, more] = [light(one), light(other)].sort((a, b) => a - b) as [number, number]
      return (more + 0.05) / (less + 0.05)
    }
    const background = (start: Element | null) => {
      for (let at = start; at; at = at.parentElement) {
        const color = getComputedStyle(at).backgroundColor
        if (parts(color)[3] === 1) return color
      }
      return 'Canvas'
    }

    if (element.matches('.on-picture')) {
      // There can be any color below it, so one is not enough.
      const { borderTopColor, borderTopWidth, boxShadow } = getComputedStyle(element, '::after')
      const inner = /^(rgba?\([^)]*\)|color\([^)]*\)|oklch\([^)]*\))/.exec(boxShadow)?.[0]
      if (parseFloat(borderTopWidth) < 2 || !inner || contrast(borderTopColor, inner) < 9) {
        problems.push('the ring has less than two clear colors')
      }
    } else {
      const { outlineStyle, outlineWidth, outlineColor, outlineOffset } = getComputedStyle(element)
      // Rings inside are on the control itself.
      const around = parseFloat(outlineOffset) < 0 ? element : element.parentElement
      if (outlineStyle === 'none' || parseFloat(outlineWidth) < 2) problems.push('there is no ring')
      else if (contrast(outlineColor, background(around)) < 3) {
        problems.push(`the ring is ${outlineColor} on ${background(around)}`)
      }
    }

    const { left, top, width, height } = element.getBoundingClientRect()
    const shows = [0.1, 0.5, 0.9].some((down) =>
      [0.1, 0.5, 0.9].some((across) => {
        const there = document.elementFromPoint(left + across * width, top + down * height)
        return there && (element.contains(there) || there.contains(element) && there.matches('label'))
      }),
    )
    if (!shows) problems.push('something covers it')
    return { name, problems }
  })
}

/**
 * Goes through everything with Tab until it is back where it began. Checks that the focus always
 * shows, that it reaches every control, and that it gets out of each.
 */
export async function tabThrough(page: Page, what: string, key: 'Tab' | 'Shift+Tab' = 'Tab') {
  const wrong: string[] = []
  await page.evaluate(() => {
    for (const element of document.querySelectorAll('[data-reached]')) {
      element.removeAttribute('data-reached')
    }
  })
  for (let count = 0; count < 200; count++) {
    await page.keyboard.press(key)
    const isBack = await page.evaluate(() => {
      const element = document.activeElement!
      // At the end of the page, the browser would come next.
      if (element === document.body || element.matches('dialog')) return false
      if (element.hasAttribute('data-reached')) return true
      element.setAttribute('data-reached', '')
      return false
    })
    if (isBack) break
    const isNowhere = await page.evaluate(() => document.activeElement!.matches('body, dialog'))
    if (isNowhere) continue
    const { name, problems } = await focused(page)
    wrong.push(...problems.map((problem) => `${name}: ${problem}`))
  }
  const missed = await page.evaluate(() => {
    const root = document.querySelector('dialog:modal') ?? document
    const controls = 'a[href], button, input, select, textarea, [tabindex="0"]'
    return [...root.querySelectorAll<HTMLInputElement>(controls)]
      .filter((element) => {
        if (element.disabled || element.tabIndex < 0 || !element.checkVisibility()) return false
        // Tab only leads to one of a group, and the arrow keys to the others.
        if (element.type === 'radio') {
          const group = root.querySelectorAll<HTMLInputElement>(`[type="radio"][name="${element.name}"]`)
          return ![...group].some((one) => one.hasAttribute('data-reached'))
        }
        return !element.hasAttribute('data-reached')
      })
      .map((element) => element.outerHTML.slice(0, 120))
  })
  expect.soft(wrong, `${what}: how the focus shows`).toEqual([])
  expect.soft(missed, `${what}: what ${key} does not reach`).toEqual([])
}
