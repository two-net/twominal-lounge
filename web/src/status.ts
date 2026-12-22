/**
 * Tells others whether someone is free (STA-1). The service has the same ones in
 * `src/visits.rs`.
 */
export type PersonStatus = 'do_not_disturb' | 'in_meeting' | 'away' | 'available'

/**
 * What each status looks like. The icons have different shapes too, because color is never
 * the only signal (ACS-2).
 */
export const statuses: Record<PersonStatus, { label: string; color: string; icon: string }> = {
  do_not_disturb: {
    label: 'Do not disturb',
    color: '#ff7d74',
    // A no-entry sign. The bar goes the other way round, which makes it a hole.
    icon: 'M-1.1 0A1.1 1.1 0 0 1 1.1 0A1.1 1.1 0 0 1-1.1 0ZM-.65-.25V.25H.65V-.25Z',
  },
  in_meeting: {
    label: 'In a meeting',
    color: '#f5b04c',
    // A speech bubble
    icon: 'M-.6-1H.6A.4.4 0 0 1 1-.6V.1A.4.4 0 0 1 .6.5H.2L-.5 1.1V.5H-.6A.4.4 0 0 1-1 .1V-.6A.4.4 0 0 1-.6-1Z',
  },
  away: {
    label: 'Away',
    color: '#a9b8f5',
    // A moon
    icon: 'M.25-1.05A1.1 1.1 0 1 0 1.05.45A1 1 0 0 1 .25-1.05Z',
  },
  available: {
    label: 'Available',
    color: '#5fd08a',
    icon: 'M-1 0A1 1 0 0 1 1 0A1 1 0 0 1-1 0Z',
  },
}
