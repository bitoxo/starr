import i18n from 'i18next'

import { formatReleased } from '@/lib/albumNotes'
import { formatNumber } from '@/lib/format'
import { focusStep, type Journey, journeyState, stateWord } from '@/lib/states'

/*
 * The second line under a member's word (Requested, Coming, There): only where it says more than
 * the word. The list, the detail view and the hero all take it from here, so they say the same. It
 * never names a reason, a service at work or what an admin has to do.
 */

/** "Out on March 12, 2027", "Out in 2027": only as precisely as it is known. */
function releaseLine(release: string): string {
  const date = formatReleased(release)
  const precision = ({ 4: 'year', 7: 'month' } as const)[release.length] ?? 'day'
  return i18n.t(`journey.line.not_out_yet_${precision}`, { date })
}

/** What a member reads beside the word of one movie, season or album; null if the word is all. */
export function memberLine(journey: Journey): string | null {
  const t = i18n.t
  const step = focusStep(journey)
  if (!step) return null
  switch (step.step) {
    case 'awaiting_approval':
      return t('journey.line.awaiting_approval')
    case 'ready': {
      if (step.status !== 'current') {
        // Only an admin says so, or it can't be found right now.
        return journey.byWord === 'marked' || journey.byWord === 'gone'
          ? t(`journey.line.byWord.${journey.byWord}`, {
              library: journey.library ?? t('downloadStage.someLibrary'),
            })
          : null
      }
      const missing = step.tracks ? step.tracks.total - step.tracks.have : 0
      return missing > 0
        ? t('journey.line.tracksMissing', { count: missing })
        : t('journey.line.partMissing')
    }
    case 'removed':
      return t('journey.line.request_again')
    case 'coming':
      break
    default:
      return null
  }
  if (step.status === 'failed') return t('journey.line.failed')
  switch (step.note) {
    case 'takes_longer':
    case 'not_found_yet':
    case 'not_found':
    case 'unavailable':
      return t(`journey.line.${step.note}`)
    case 'not_out_yet':
      return step.release ? releaseLine(step.release) : null
    default:
      return null
  }
}

/** A season or an album of a request. */
type Unit = { season?: number | null; album?: { title: string } | null; journey: Journey }

/** "Seasons 1, 3", "Homogenic, Vespertine": seasons or albums by name; null for a movie. */
export function unitNames(units: Omit<Unit, 'journey'>[]): string | null {
  const albums = units.flatMap((u) => (u.album ? [u.album.title] : []))
  if (albums.length > 0) return albums.join(', ')
  const seasons = units.flatMap((u) => (u.season != null ? [formatNumber(u.season)] : []))
  return seasons.length > 0
    ? i18n.t('journey.seasons', { count: seasons.length, numbers: seasons.join(', ') })
    : null
}

/**
 * The lines under the word of a whole request. What is the same for every season or album stands
 * once; else each says what the word above does not ("Season 2: Coming").
 */
export function memberLines(units: Unit[], word: string): string[] {
  const groups = new Map<string, Unit[]>()
  for (const unit of units) {
    const state = journeyState(unit.journey)
    const own = state && stateWord(state)
    const text = [own === word ? null : own, memberLine(unit.journey)].filter(Boolean).join(' · ')
    groups.set(text, [...(groups.get(text) ?? []), unit])
  }
  return [...groups]
    .filter(([text]) => text !== '')
    .map(([text, some]) => {
      const names = some.length < units.length ? unitNames(some) : null
      return names ? `${names}: ${text}` : text
    })
}
