const time = new Intl.DateTimeFormat('en', { hour: 'numeric', minute: '2-digit' })
const dayAndTime = new Intl.DateTimeFormat('en', {
  month: 'short',
  day: 'numeric',
  hour: 'numeric',
  minute: '2-digit',
})
const full = new Intl.DateTimeFormat('en', { dateStyle: 'medium', timeStyle: 'short' })

/** A time that the service has sent, with the day and the year only if they are not the current ones. */
export function describeTime(text: string): string {
  const [date, now] = [new Date(text), new Date()]
  if (date.toDateString() === now.toDateString()) return time.format(date)
  return (date.getFullYear() === now.getFullYear() ? dayAndTime : full).format(date)
}

/** How long a mute or a ban goes on. One without an end is for good. */
export function describeEnd(until: string | null): string {
  return until === null ? 'for good' : `until ${describeTime(until)}`
}
