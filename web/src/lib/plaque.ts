import i18n from 'i18next'

import { formatDate, formatDayMonth } from '@/lib/format'
import { memberLine } from '@/lib/memberLine'
import { focusStep, journeyState, type JourneyUnit, type StateView } from '@/lib/states'

/*
 * The second line of the hero's status plaque (A4): only what the API says, from the title's
 * journeys (the line every member view shows, else when it was requested) and, for a title that is
 * there, the media server it opens in.
 */

/** "Nov 3" this year, "Nov 3, 2025" before (an old date must not read like last week). */
function day(iso: string): string | null {
  const date = new Date(iso)
  if (Number.isNaN(date.getTime())) return null
  return date.getFullYear() === new Date().getFullYear() ? formatDayMonth(iso) : formatDate(iso)
}

/** The first done step of one of `kinds` with a time, and the journey it belongs to. */
function doneStep(units: JourneyUnit[], kinds: string[]) {
  for (const unit of units) {
    const step = unit.journey.steps.find(
      (s) => kinds.includes(s.step) && s.status === 'done' && s.at,
    )
    if (step?.at) return { at: step.at, library: unit.journey.library }
  }
  return null
}

/** "in Jellyfin since Nov 3", "Waiting for approval", "requested Nov 2"; null when nothing is known. */
export function plaqueDetail(
  state: StateView,
  units: JourneyUnit[],
  service?: string | null,
): string | null {
  const t = i18n.t
  const unit = units.find((u) => journeyState(u.journey)?.key === state.key)
  switch (state.key) {
    case 'there': {
      if (!service) return null
      // "Since" only from a journey that arrived in that very server.
      const ready = doneStep(units, ['ready'])
      const date = ready && ready.library?.includes(service) ? day(ready.at) : null
      return date
        ? t('member:discover.hero.plaque.inServiceSince', { service, date })
        : t('member:discover.hero.plaque.inService', { service })
    }
    case 'partlyThere':
      return service ? t('member:discover.hero.plaque.inService', { service }) : null
    case 'requested':
    case 'coming': {
      const line = unit && memberLine(unit.journey)
      if (line) return line
      const requested = doneStep(units, ['requested'])
      const date = requested ? day(requested.at) : null
      return date ? t('member:discover.hero.plaque.requested', { date }) : null
    }
    // Someone else's request: their journey is not the member's to show.
    case 'requestedByOthers':
      return null
    default: {
      const line = unit && memberLine(unit.journey)
      if (line) return line
      // It ended then.
      const at = unit && focusStep(unit.journey)?.at
      const date = at ? day(at) : null
      return date ? t('member:discover.hero.plaque.since', { date }) : null
    }
  }
}
