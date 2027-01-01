import { useTranslation } from 'react-i18next'

import { isThere, type MixAbout, type MixReason, type MyMix } from '@/api/mixes'
import {
  formatHour,
  formatLongDayMonth,
  formatLongMonth,
  formatNumber,
  formatWeekdayOf,
  formatYearMonth,
} from '@/lib/format'
import { daysAgo, isOccasion, thirdOfMonth } from '@/lib/mixes'

/** A last play longer ago than this is told by its month. */
const DAY_MATTERS = 60

/** The next one is still to come. One that found nothing new stays past its time. */
const isUpcoming = (iso: string | null | undefined): iso is string =>
  iso != null && new Date(iso).getTime() > Date.now()

/** What Starr says about mixes: the server only gives the facts. */
export function useMixWords() {
  const { t } = useTranslation('member')
  const plays = (count: number) => t('listening.plays', { count, number: formatNumber(count) })
  const since = (iso: string) =>
    t(`forYou.third.${thirdOfMonth(iso)}`, { month: formatLongMonth(iso) })
  const until = ({ renewedAt }: MyMix) =>
    isUpcoming(renewedAt) ? formatHour(new Date(renewedAt).getHours()) : null

  /** Under its cover: why it exists, in a few words. */
  const short = (mix: MyMix): string | null => {
    const { about } = mix
    switch (about?.kind) {
      case 'yourDay': {
        const time = until(mix)
        const what = t(`forYou.short.yourDay.${about.part}`)
        return time ? `${what} ${t('forYou.short.until', { time })}` : what
      }
      case 'yourMix':
        return t('forYou.short.yourMix', { count: about.plays, number: formatNumber(about.plays) })
      case 'onRepeat':
        return t('forYou.short.onRepeat', { since: since(about.since) })
      case 'aroundArtist':
        return t('forYou.short.aroundArtist', {
          count: about.beside,
          number: formatNumber(about.beside),
          plays: plays(about.plays),
        })
      case 'neverHeard':
        return t('forYou.short.neverHeard', {
          count: about.songs,
          number: formatNumber(about.songs),
        })
      case 'backThen':
        return t(about.month ? 'forYou.short.backThenMonth' : 'forYou.short.backThenYear', {
          plays: plays(about.plays),
        })
      case 'occasion':
        return isOccasion(mix.family)
          ? t(`forYou.short.occasion.${mix.family}`, {
              count: about.songs,
              number: formatNumber(about.songs),
            })
          : null
      default:
        return null
    }
  }

  /** On its page: the same with more to it. */
  const why = ({ about, family }: MyMix): string | null => {
    switch (about?.kind) {
      case 'yourDay':
        return t(`forYou.why.yourDay.${about.part}`, { plays: plays(about.plays) })
      case 'yourMix':
        return t('forYou.why.yourMix', { plays: plays(about.plays) })
      case 'onRepeat':
        return t('forYou.why.onRepeat', {
          since: since(about.since),
          number: formatNumber(about.plays),
        })
      case 'aroundArtist':
        return t('forYou.why.aroundArtist', {
          count: about.beside,
          number: formatNumber(about.beside),
          artist: about.artist,
          plays: formatNumber(about.plays),
        })
      case 'neverHeard':
        return t('forYou.why.neverHeard', { number: formatNumber(about.songs) })
      case 'backThen':
        return t(about.month ? 'forYou.why.backThenMonth' : 'forYou.why.backThenYear', {
          when: formatYearMonth(about.year, about.month),
          plays: plays(about.plays),
        })
      case 'occasion':
        return isOccasion(family)
          ? t(`forYou.why.occasion.${family}`, { number: formatNumber(about.songs) })
          : null
      default:
        return null
    }
  }

  /** When it was put together, that it is in the app, and what comes after it. Nothing of one that isn't there. */
  const when = (mix: MyMix, available: boolean): string[] => {
    if (mix.state !== 'inApp' || !mix.builtAt) return []
    const days = daysAgo(mix.builtAt)
    const there =
      days <= 0
        ? t('forYou.meta.since.today')
        : days === 1
          ? t('forYou.meta.since.yesterday')
          : days < 7
            ? t('forYou.meta.since.weekday', { when: formatWeekdayOf(mix.builtAt) })
            : t('forYou.meta.since.date', { when: formatLongDayMonth(mix.builtAt) })
    if (!available || !isUpcoming(mix.renewedAt)) return [there]
    return [
      there,
      mix.family === 'yourDay'
        ? t('forYou.next.yourDay', { time: until(mix) })
        : t(`forYou.next.${mix.family}`),
    ]
  }

  /** Why a track is in the mix. */
  const reason = (reason: MixReason, about: MixAbout | null | undefined): string => {
    const why = heardOf(reason, about)
    return about?.kind === 'occasion' ? t('forYou.reason.fits', { reason: why }) : why
  }

  /** What the member has to do with the track. */
  const heardOf = (reason: MixReason, about: MixAbout | null | undefined): string => {
    const count = reason.plays
    const number = formatNumber(count)
    switch (reason.kind) {
      case 'playedSince':
        return t('forYou.reason.playedSince', {
          count,
          number,
          when: formatLongDayMonth(reason.since),
        })
      case 'playedIn':
        return t(reason.month ? 'forYou.reason.playedInMonth' : 'forYou.reason.playedInYear', {
          count,
          number,
          when: formatYearMonth(reason.year, reason.month),
        })
      case 'playedAt':
        return t(`forYou.reason.playedAt.${reason.part}`, { count, number })
      case 'artistPlayedAt':
        return t(`forYou.reason.artistPlayedAt.${reason.part}`, { count, number })
      case 'playedLast':
        return daysAgo(reason.last) <= DAY_MATTERS
          ? t('forYou.reason.playedLastDay', {
              count,
              number,
              when: formatLongDayMonth(reason.last),
            })
          : t('forYou.reason.playedLastMonth', {
              count,
              number,
              when: formatLongMonth(reason.last),
            })
      case 'artistPlayed':
      case 'guestPlayed':
      case 'genrePlayed':
        return t(`forYou.reason.${reason.kind}`, { count, number })
      case 'beside': {
        const sessions = t('forYou.reason.sessions', {
          count: reason.sessions,
          number: formatNumber(reason.sessions),
          artist: about?.kind === 'aroundArtist' ? about.artist : '',
        })
        return count === 0
          ? t('forYou.reason.besideNever', { sessions })
          : t('forYou.reason.beside', { count, number, sessions })
      }
    }
  }

  /** What is missing for a mix; too little heard at all is said once, by {@link heard}. */
  const shortage = ({ family, shortage }: MyMix): string | null => {
    const { noLead, tracks } = shortage ?? {}
    if (shortage?.measured) return measured(shortage.measured, 1)
    if (noLead?.kind === 'tooSmall') {
      return t('forYou.shortage.tooSmall', {
        songs: formatNumber(noLead.songsNeeded),
        plays: formatNumber(noLead.playsNeeded),
      })
    }
    if (noLead) {
      return t('forYou.shortage.alone', { sessions: formatNumber(noLead.sessionsNeeded) })
    }
    if (family === 'yourMixes') return t('forYou.shortage.corners')
    if (!tracks) return null
    if (tracks.found === 0) {
      return t('forYou.shortage.none', { needed: formatNumber(tracks.needed) })
    }
    return t('forYou.shortage.tracks', {
      count: tracks.found,
      found: formatNumber(tracks.found),
      needed: formatNumber(tracks.needed),
    })
  }

  /** Of so many mixes for an occasion: too few songs are measured. */
  const measured = ({ found, needed }: { found: number; needed: number }, count: number) =>
    t('forYou.shortage.measured', {
      count,
      found: formatNumber(found),
      needed: formatNumber(needed),
    })

  const heard = ({ shortage }: MyMix): string | null =>
    shortage?.plays && shortage.artists
      ? t('forYou.shortage.heard', {
          plays: plays(shortage.plays.found),
          playsNeeded: formatNumber(shortage.plays.needed),
          artists: t('forYou.shortage.artists', {
            count: shortage.artists.found,
            number: formatNumber(shortage.artists.found),
          }),
          artistsNeeded: formatNumber(shortage.artists.needed),
        })
      : null

  /**
   * Where a mix stands that is not simply in the app. `told`: the page says already that the music
   * server cannot be reached.
   */
  const state = (mix: MyMix, told = false): string | null => {
    const delayed = mix.delayed && !told
    switch (mix.state) {
      case 'inApp':
        return null
      case 'waiting':
        if (isThere(mix)) {
          if (delayed) return t('forYou.state.readyDelayed')
          return t(mix.delayed ? 'forYou.state.readyHeld' : 'forYou.state.ready')
        }
        if (delayed) return t('forYou.state.delayed')
        return t(
          mix.family === 'yourMixes' && !mix.slot
            ? 'forYou.state.waitingAll'
            : 'forYou.state.waiting',
        )
      case 'tooLittle':
        return heard(mix) ?? shortage(mix)
      case 'removing':
        return delayed
          ? `${t('forYou.state.removing')} ${t('forYou.state.delayed')}`
          : t('forYou.state.removing')
      default:
        return t(`forYou.state.${mix.state}`)
    }
  }

  return { short, why, when, reason, heard, measured, state }
}
