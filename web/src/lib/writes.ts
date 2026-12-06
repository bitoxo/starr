import type { components } from '@/api/schema'
import type { HeldTitle } from '@/api/services'
import type { StatusTone } from '@/components/StatusChip'
import { inboxLink } from '@/lib/attention'

/*
 * One writes vocabulary for every admin page: Plan only · On · Paused · Waits for you (n). The
 * server derives the state per service; this table is the only place that gives it a tone, and
 * `WritesControl` the only place that shows it.
 */

export type ServiceWrites = components['schemas']['ServiceWrites']
export type WritesState = components['schemas']['WritesState']

export const WRITES_TONE: Record<WritesState, StatusTone> = {
  planOnly: 'neutral',
  live: 'ok',
  paused: 'warn',
}

/** Where "Waits for you" leads: the Inbox item about it, else the Inbox. */
export function waitingLink(serviceId: number, writes: ServiceWrites): string {
  switch (writes.waiting?.reason) {
    case 'held':
      return inboxLink(`held:${serviceId}`)
    case 'planHeld':
      return inboxLink(`plan:${serviceId}`)
    default:
      return '/admin/inbox'
  }
}

/** "Severance S03", "The Matrix", "Radiohead – OK Computer": a held title as one line. */
export function heldLabel(title: HeldTitle): string {
  if (title.album) return `${title.title} – ${title.album}`
  return title.season != null
    ? `${title.title} S${String(title.season).padStart(2, '0')}`
    : title.title
}
