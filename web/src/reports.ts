/** Who or what the user is telling the admins about (MOD-2). */
export interface Reported {
  /** Who it is, or who has written the message. */
  username: string
  /** Not set if the report is about the person. */
  message?: { id: number; text: string }
}

/** Every reason for a report. The service has the same ones in `src/models.rs`. */
export const reasons = [
  { value: 'harassment', label: 'Harassment or bullying' },
  { value: 'hate', label: 'Hate speech' },
  { value: 'threats', label: 'Threats or violence' },
  { value: 'sexual', label: 'Sexual content' },
  { value: 'spam', label: 'Spam or scam' },
  { value: 'other', label: 'Something else' },
] as const

export type Reason = (typeof reasons)[number]['value']

/** The longest note, in characters. The service refuses longer ones. */
export const MAX_NOTE = 500
