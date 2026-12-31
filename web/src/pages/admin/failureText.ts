import { useTranslation } from 'react-i18next'

import { useSourceMove } from '@/api/categories'
import { type EventPart, REMOVED_SOURCE, sourceName, starrsLine } from '@/lib/requestEvents'
import { ARTIST_OFF } from '@/lib/services'
import type { Journey } from '@/lib/states'

/** What Starr wrote, in the admin's language; what others wrote stays as it is. */
export function useEventText() {
  const { t } = useTranslation('admin')
  const place = (name: string | undefined) =>
    name === REMOVED_SOURCE ? t('requests.event.removedSource') : sourceName(name)
  return (part: EventPart): string => {
    if (!('line' in part)) return part.text
    const { count, ...values } = part.values
    return t(`requests.event.${part.line}`, {
      ...values,
      from: place(values.from),
      to: place(values.to),
      count: Number(count ?? 0),
    })
  }
}

/**
 * What helps with an album Lidarr does not search for as it does not monitor the artist: once
 * Starr is the source of music, moving it. `needed`: there is such an album.
 */
export function useArtistOffText(needed: boolean) {
  const { t } = useTranslation('admin')
  const offer = useSourceMove({ enabled: needed }).data
  const context = offer?.to === 'wishlist' && offer.albums + offer.moving > 0 ? 'move' : undefined
  return (source: string) => t('acquisitions.artistOff', { source, context })
}

/** Why a source did not take something: Starr's sentence where it has one, else the error. */
export function useFailureText(failures: { errorCode?: string | null }[]) {
  const artistOff = useArtistOffText(failures.some((f) => f.errorCode === ARTIST_OFF))
  const eventText = useEventText()
  return (
    failure: { errorCode?: string | null; lastError?: string | null },
    source?: string | null,
  ): string => {
    if (failure.errorCode === ARTIST_OFF) return artistOff(source ?? '–')
    const line = starrsLine(failure.lastError)
    return line ? eventText(line) : (failure.lastError ?? '')
  }
}

/** The units with the reasons of failed steps in the admin's language. */
export function useTranslatedFailures() {
  const eventText = useEventText()
  return <T extends { journey: Journey }>(units: T[]): T[] =>
    units.map((unit) => ({
      ...unit,
      journey: {
        ...unit.journey,
        steps: unit.journey.steps.map((step) => {
          // An admin's reason stays word for word, even if it reads like one of Starr's.
          const refused = step.step === 'declined' || step.step === 'revoked'
          const line = step.status === 'failed' && !refused && starrsLine(step.detail)
          return line ? { ...step, detail: eventText(line) } : step
        }),
      },
    }))
}
