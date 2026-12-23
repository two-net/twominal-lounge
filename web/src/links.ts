/** A piece of a message, which is a link if it has an address. */
export interface Part {
  text: string
  url?: string
}

/** Invisible characters can turn the direction of text around, which would disguise an address. */
const address = /\bhttps?:\/\/[^\s<>"\u200e\u200f\u202a-\u202e\u2066-\u2069]+/gi

/**
 * Finds the links in a message (CHT-3). Only addresses of web pages count, so nothing else can
 * happen on a click. Show every part as text, and never as HTML (SEC-6).
 */
export function findLinks(text: string): Part[] {
  const parts: Part[] = []
  let end = 0
  for (const { 0: found, index } of text.matchAll(address)) {
    const link = withoutSentence(found)
    if (!URL.canParse(link)) continue
    if (index > end) parts.push({ text: text.slice(end, index) })
    parts.push({ text: link, url: new URL(link).href })
    end = index + link.length
  }
  if (end < text.length) parts.push({ text: text.slice(end) })
  return parts
}

/** Leaves out what belongs to the sentence around a link, such as a full stop. */
function withoutSentence(link: string): string {
  while (true) {
    const last = link.at(-1)!
    const isClosing = last === ')' && link.split(')').length > link.split('(').length
    if (!isClosing && !`.,;:!?'*_…”’]}`.includes(last)) return link
    link = link.slice(0, -1)
  }
}
