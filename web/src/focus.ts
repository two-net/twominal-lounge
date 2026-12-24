/**
 * Keeps the focus from getting lost. When the button or field that has it goes away, browsers put
 * it nowhere, and people who use a keyboard or a screen reader would have to start over. With this,
 * it goes to `fallback` instead. If parts of the page inside each other have one, the innermost
 * wins.
 */
export function keepFocus(fallback: () => HTMLElement | null | undefined) {
  return (part: HTMLElement) => {
    /** What had the focus last, unless the user has taken it from there. */
    let last: Element | undefined
    const isNowhere = () => !document.activeElement || document.activeElement === document.body

    function note({ target }: FocusEvent) {
      last = target as Element
    }

    /** Some browsers also report this when it goes away, and it is still there until after that. */
    function leave({ target }: FocusEvent) {
      queueMicrotask(() => {
        if (last === target && last?.isConnected && isNowhere()) last = undefined
      })
    }

    const observer = new MutationObserver(() => {
      if (!last || last.isConnected) return
      last = undefined
      if (isNowhere()) fallback()?.focus()
    })
    part.addEventListener('focusin', note)
    part.addEventListener('focusout', leave)
    observer.observe(part, { childList: true, subtree: true })
    return () => {
      part.removeEventListener('focusin', note)
      part.removeEventListener('focusout', leave)
      observer.disconnect()
    }
  }
}
