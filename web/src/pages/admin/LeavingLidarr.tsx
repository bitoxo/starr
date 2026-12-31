import type { ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'

import { type LeavingLidarrState, type LeavingStep, useLeavingLidarr } from '@/api/leavingLidarr'
import { Details } from '@/components/Disclosure'
import { StatusChip, type StatusTone } from '@/components/StatusChip'
import { Button } from '@/components/ui/button'
import { OPEN_MUSIC } from '@/lib/attention'
import { formatRelative } from '@/lib/format'
import { OPEN_ALBUMS, SORTER } from '@/lib/services'

import { AdminDocsLink } from './AdminDocsLink'
import { WatchedArtists } from './WatchedArtists'

type Standing = LeavingStep['status'] | 'unknown'

const TONE: Record<Standing, StatusTone> = {
  done: 'ok',
  open: 'warn',
  unknown: 'neutral',
  not_needed: 'neutral',
  blocked: 'neutral',
}

/** The server calls a step open also while nobody has looked yet; here that is said. */
function standingOf({ step, status }: LeavingStep, state: LeavingLidarrState): Standing {
  if (status !== 'open') return status
  if (step === 'music_server' && state.musicServers.length > 0) return 'unknown'
  if (step === 'watched_artists') {
    const unread = state.lidarr.filter((l) => !l.artists.settledAt && !l.artists.fetchedAt)
    if (unread.length > 0 && leftBehind(state) === 0) return 'unknown'
  }
  return status
}

/** Artists that a Lidarr watches and nobody follows here, unless the admin settled them. */
function leftBehind(state: LeavingLidarrState): number {
  return state.lidarr.reduce((sum, l) => sum + (l.artists.settledAt ? 0 : l.artists.left), 0)
}

/**
 * The way out of Lidarr, step by step: how each one is and where to do it. Folded up while Lidarr
 * is the source of music; nothing at all once neither it nor an album of it is left.
 */
export function LeavingLidarr({ wishlist }: { wishlist: boolean }) {
  const { t } = useTranslation('admin')
  const state = useLeavingLidarr().data
  if (!state || (state.lidarr.length === 0 && state.openAlbums.length === 0)) return null
  const needed = state.steps.filter((s) => s.status !== 'not_needed')
  return (
    <Details
      label={t('leaving.title')}
      open={wishlist}
      className="rounded-card border border-line px-4 py-3"
      summaryClassName="text-text max-lg:py-2.5"
      summary={
        <>
          <span className="font-medium">{t('leaving.title')}</span>{' '}
          <span className="type-data text-sm text-text-3">
            {t('leaving.progress', {
              done: needed.filter((s) => s.status === 'done').length,
              total: needed.length,
            })}
          </span>
        </>
      }
    >
      <p className="mt-1 max-w-prose text-sm text-text-2">{t('leaving.text')}</p>
      {wishlist && state.lidarr.length > 0 && (
        <p className="mt-2 max-w-prose text-sm text-text">{t('leaving.beside')}</p>
      )}
      <AdminDocsLink topic="leaving" className="mt-1" />
      <ol className="mt-3 divide-y divide-line border-t border-line">
        {state.steps.map((step) => {
          const standing = standingOf(step, state)
          return (
            <li
              key={step.step}
              className="flex items-center gap-x-4 gap-y-1 py-2.5 max-sm:flex-col max-sm:items-start"
            >
              <div className="min-w-0 flex-1">
                <p className="font-medium text-text">{t(`leaving.steps.${step.step}.title`)}</p>
                <p className="max-w-prose text-sm break-words text-text-2">
                  <StepText step={step} standing={standing} state={state} />
                </p>
              </div>
              <Where step={step.step} standing={standing} state={state} wishlist={wishlist} />
              <StatusChip tone={TONE[standing]} className="max-sm:order-first">
                {t(`leaving.status.${standing}`)}
              </StatusChip>
            </li>
          )
        })}
      </ol>
    </Details>
  )
}

/** What is known about a step. */
function StepText({
  step: { step, blockedBy },
  standing,
  state,
}: {
  step: LeavingStep
  standing: Standing
  state: LeavingLidarrState
}): ReactNode {
  const { t } = useTranslation('admin')
  if (standing === 'blocked') {
    const steps = blockedBy.map((name) => t(`leaving.steps.${name}.title`)).join(', ')
    return t('leaving.first', { steps })
  }
  const album = state.firstAlbum
  switch (step) {
    case 'music_server': {
      const names = state.musicServers.join(', ')
      if (standing === 'unknown') return t('leaving.steps.music_server.unknown', { names })
      return standing === 'done' && state.libraryReadAt
        ? t('leaving.steps.music_server.done', { names, when: formatRelative(state.libraryReadAt) })
        : t('leaving.steps.music_server.open')
    }
    case 'adapters':
      if (standing === 'not_needed') return t('leaving.steps.adapters.not_needed')
      return standing === 'done'
        ? t('leaving.steps.adapters.done', {
            names: state.adapters
              .filter((a) => a.state === 'connected')
              .map((a) => a.name)
              .join(', '),
          })
        : t('leaving.steps.adapters.open')
    case 'sorter':
      if (standing === 'not_needed') return t('leaving.steps.sorter.not_needed')
      return t(standing === 'done' ? 'leaving.steps.sorter.done' : 'leaving.steps.sorter.open')
    case 'wishlist':
      if (standing === 'done') return t('leaving.steps.wishlist.done')
      return state.source
        ? t('leaving.steps.wishlist.open', { source: state.source })
        : t('leaving.steps.wishlist.openNone')
    case 'first_album':
      return standing === 'done' && album
        ? t('leaving.steps.first_album.done', {
            artist: album.artist,
            title: album.title,
            when: formatRelative(album.at),
          })
        : t('leaving.steps.first_album.open')
    case 'open_albums':
      return standing === 'done'
        ? t('leaving.steps.open_albums.done')
        : t('leaving.steps.open_albums.open', { count: state.openAlbums.length })
    case 'watched_artists':
      if (standing === 'open') {
        return t('leaving.steps.watched_artists.open', { count: leftBehind(state) })
      }
      if (standing === 'unknown') return t('leaving.steps.watched_artists.unknown')
      return t(
        standing === 'done'
          ? 'leaving.steps.watched_artists.done'
          : 'leaving.steps.watched_artists.not_needed',
      )
    case 'remove_lidarr':
      return t(
        standing === 'done'
          ? 'leaving.steps.remove_lidarr.done'
          : 'leaving.steps.remove_lidarr.open',
      )
  }
}

/** Where a step is done, for one that can be done now. */
function Where({
  step,
  standing,
  state,
  wishlist,
}: {
  step: LeavingStep['step']
  standing: Standing
  state: LeavingLidarrState
  wishlist: boolean
}) {
  const { t } = useTranslation('admin')
  // Also when it is done: there it can be taken back.
  if (step === 'watched_artists') return <WatchedArtists lidarr={state.lidarr} />
  if (standing === 'done' || standing === 'blocked') return null
  // On this page a plain anchor: the browser goes there again, however often it is followed.
  const here = (hash: string, label: string) => <a href={hash}>{label}</a>
  let link: ReactNode = null
  switch (step) {
    case 'music_server':
      link = here('#open-in', t('leaving.steps.music_server.to'))
      break
    case 'adapters':
      // Its block shows with Starr as the source, or while there is one.
      if (wishlist || state.adapters.length > 0) {
        link = here('#own-services', t('leaving.steps.adapters.to'))
      }
      break
    case 'sorter':
      if (wishlist || state.sorter) link = here(SORTER.hash, t('leaving.steps.sorter.to'))
      break
    case 'wishlist':
      link = here('#starr', t('leaving.steps.wishlist.to'))
      break
    case 'first_album':
      link = <Link to={OPEN_MUSIC}>{t('leaving.steps.first_album.to')}</Link>
      break
    case 'open_albums':
      link = here(OPEN_ALBUMS.hash, t('leaving.steps.open_albums.to'))
      break
    case 'remove_lidarr':
      link = <Link to="/admin/media/services">{t('leaving.steps.remove_lidarr.to')}</Link>
      break
  }
  return (
    link && (
      <Button asChild size="sm" variant="ghost" className="max-sm:-ml-3.5">
        {link}
      </Button>
    )
  )
}
