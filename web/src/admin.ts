import type { NamedPet } from './appearance'
import type { Reason } from './reports'

/**
 * What admins get from the service (MOD-4), which has the same types in `src/admins.rs`. It checks
 * the role again with every request, whatever this app shows.
 */

/** A report that someone has sent. */
export interface Case {
  id: number
  reporter: string
  reported: string
  reason: Reason
  /** Can contain anything, like the message, so only ever show it as text (SEC-6). */
  note: string | null
  /** The copy of the reported message, if the report is about one. */
  message_text: string | null
  /** The original, for as long as it can be deleted. */
  message_id: number | null
  reported_at: string
  /** What an admin has written about it. Not set while the report is open. */
  outcome: string | null
}

export interface CasePage {
  /** The latest one comes first. */
  reports: Case[]
  has_more: boolean
}

/** What admins have to know about someone. */
export interface PersonRecord {
  username: string
  is_admin: boolean
  /** Not set if they are offline. */
  whereabouts: 'in_lounge' | 'in_line' | null
  muted_until: string | null
  /** The end is not set if it is for good. */
  ban: { until: string | null } | null
  /** The pet that is out. */
  pet: NamedPet | null
}

/** How long a mute or a ban can be. */
export type Length = { minutes: number } | 'for_good'

export const lengths: { label: string; length: Length }[] = [
  { label: '10 minutes', length: { minutes: 10 } },
  { label: '1 hour', length: { minutes: 60 } },
  { label: '1 day', length: { minutes: 24 * 60 } },
  { label: '7 days', length: { minutes: 7 * 24 * 60 } },
  { label: '30 days', length: { minutes: 30 * 24 * 60 } },
]

/** Only a ban can be for good. */
export const banLengths = [...lengths, { label: 'For good', length: 'for_good' as const }]

/** The longest outcome, in characters. The service refuses longer ones. */
export const MAX_OUTCOME = 500
