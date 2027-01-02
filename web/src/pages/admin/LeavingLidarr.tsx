import { ChevronDownIcon } from 'lucide-react'
import { type ReactNode, useId, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, useLocation } from 'react-router'

import { type LeavingLidarrState, type LeavingStep, useLeavingLidarr } from '@/api/leavingLidarr'
import { Disclosure } from '@/components/Disclosure'
import { ProgressFill } from '@/components/ProgressFill'
import { StatusChip, type StatusTone } from '@/components/StatusChip'
import { Button } from '@/components/ui/button'
import { OPEN_MUSIC } from '@/lib/attention'
import { formatRelative } from '@/lib/format'
import { focusElement } from '@/lib/returnFocus'
import { MUSIC_SERVER, OPEN_ALBUMS, OWN_SERVICES, SORTER } from '@/lib/services'
import { cn } from '@/lib/utils'

import { AdminDocsLink } from './AdminDocsLink'
import { MoveOpenAlbums } from './MoveOpenAlbums'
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

interface Leaving {
  state: LeavingLidarrState
  /** What to do now, or what to wait for when nothing can be done. */
  next: { step: LeavingStep; standing: Standing }
  left: number
  done: number
}

/** Open, but nothing to do about it right now: it goes on by itself. */
function isWaiting({ step }: LeavingStep, standing: Standing, state: LeavingLidarrState) {
  if (step === 'music_server') return standing === 'unknown'
  return (
    step === 'open_albums' &&
    !state.openAlbums.some((a) => a.state === 'can_move' || a.state === 'moving')
  )
}

/**
 * Where an admin is on the way out of Lidarr. `null` for everybody else: whoever gets music by
 * Lidarr, or has no source yet, and whoever has neither a Lidarr nor an open album of one.
 */
export function useLeaving(): Leaving | null {
  const state = useLeavingLidarr().data
  if (!state || (state.lidarr.length === 0 && state.openAlbums.length === 0)) return null
  if (state.steps.find((s) => s.step === 'wishlist')?.status !== 'done') return null
  const needed = state.steps.filter((s) => s.status !== 'not_needed')
  const open = needed
    .map((step) => ({ step, standing: standingOf(step, state) }))
    .filter(({ standing }) => standing === 'open' || standing === 'unknown')
  const next = open.find(({ step, standing }) => !isWaiting(step, standing, state)) ?? open[0]
  if (!next) return null
  const done = needed.filter((s) => s.status === 'done').length
  return { state, next, done, left: needed.length - done }
}

/** Neither a service nor the sorter is set up. Both are optional. */
const byHandSoFar = ({ steps }: LeavingLidarrState) =>
  steps.every((s) => (s.step !== 'adapters' && s.step !== 'sorter') || s.status === 'not_needed')

/** The way out of Lidarr: the next step with its button, and all of them on demand. */
export function LeavingLidarr() {
  const leaving = useLeaving()
  return leaving && <Card leaving={leaving} />
}

function Card({ leaving }: { leaving: Leaving }) {
  const { t } = useTranslation('admin')
  const { state, next, done, left } = leaving
  const name = next.step.step
  const id = useId()
  const { hash } = useLocation()
  // A link to the open albums opens the steps they are in: on arrival, then it is up to the admin.
  const [all, setAll] = useState(hash === OPEN_ALBUMS.hash && name !== 'open_albums')
  const [artists, setArtists] = useState(false)
  const heading = useRef<HTMLHeadingElement>(null)
  const opener = useRef<HTMLElement | null>(null)
  const openArtists = (button: HTMLElement) => {
    opener.current = button
    setArtists(true)
  }
  const text = <StepText step={next.step} standing={next.standing} state={state} />
  const turnOff = (
    <div className="flex flex-col gap-1">
      {state.lidarr.length > 0 && (
        <p className="max-w-prose text-sm text-text-2">{t('leaving.beside')}</p>
      )}
      <AdminDocsLink topic="leaving" />
    </div>
  )
  // Said with the step it is about, before that with all of them.
  const removing = name === 'remove_lidarr'
  return (
    <section
      aria-labelledby={`${id}-title`}
      className="flex flex-col gap-4 rounded-panel border border-line bg-night-1 px-5 py-4"
    >
      <div className="flex flex-col gap-2">
        <div className="flex flex-wrap items-baseline justify-between gap-x-4 gap-y-1">
          <h2 id={`${id}-title`} className="type-display text-lg font-bold text-text">
            {t('leaving.title')}
          </h2>
          <p className="type-data text-sm text-text-2">{t('leaving.left', { count: left })}</p>
        </div>
        <div aria-hidden className="h-1.5 overflow-hidden rounded-full bg-line">
          <ProgressFill value={done / (done + left)} />
        </div>
      </div>
      <div className="flex flex-col gap-3">
        <div>
          <p className="text-sm text-text-3">{t('leaving.next')}</p>
          <h3 ref={heading} className="text-base font-semibold text-text outline-none">
            {t(`leaving.steps.${name}.title`)}
          </h3>
          {name !== 'open_albums' && (
            <p className="max-w-prose text-sm break-words text-text-2">{text}</p>
          )}
          {name === 'first_album' && byHandSoFar(state) && (
            <p className="max-w-prose pt-1 text-sm text-text-2">
              {t('leaving.before.text')}{' '}
              <Link
                to={OWN_SERVICES}
                className="relative whitespace-nowrap text-text underline decoration-text-3 underline-offset-4 transition-colors after:absolute after:inset-x-0 after:-inset-y-3 hover:decoration-text"
              >
                {t('leaving.before.to')}
              </Link>
            </p>
          )}
        </div>
        {name === 'open_albums' ? (
          <MoveOpenAlbums step={text} primary />
        ) : (
          <Where key={name} step={name} primary onArtists={openArtists} />
        )}
        {removing && turnOff}
      </div>
      <div className="border-t border-line pt-3">
        <Button
          size="sm"
          variant="ghost"
          className="-ml-3"
          aria-expanded={all}
          onClick={() => setAll(!all)}
        >
          <ChevronDownIcon
            aria-hidden
            className={cn('motion-safe:transition-transform', all && 'rotate-180')}
          />
          {t('leaving.all')}
        </Button>
        <Disclosure open={all}>
          <ol className="divide-y divide-line pt-1">
            {state.steps.map((step) => {
              const standing = standingOf(step, state)
              const about = <StepText step={step} standing={standing} state={state} />
              // Above while it is their turn, otherwise here: never twice.
              const moving = step.step === 'open_albums' && name !== 'open_albums'
              return (
                <li
                  key={step.step}
                  className="flex items-center gap-x-4 gap-y-1 py-2.5 max-sm:flex-col max-sm:items-start"
                >
                  <div className="min-w-0 flex-1">
                    <p className="font-medium text-text">{t(`leaving.steps.${step.step}.title`)}</p>
                    {moving ? (
                      <MoveOpenAlbums step={about} />
                    ) : (
                      <p className="max-w-prose text-sm break-words text-text-2">{about}</p>
                    )}
                  </div>
                  {!moving && hasWhere(step.step, standing, state) && (
                    <Where step={step.step} onArtists={openArtists} />
                  )}
                  <StatusChip tone={TONE[standing]} className="max-sm:order-first">
                    {t(`leaving.status.${standing}`)}
                  </StatusChip>
                </li>
              )
            })}
          </ol>
          {!removing && <div className="pt-2">{turnOff}</div>}
        </Disclosure>
      </div>
      <WatchedArtists
        lidarr={state.lidarr}
        open={artists}
        onOpenChange={setArtists}
        onCloseAutoFocus={(event) => {
          // The button goes with its step once the artists are dealt with.
          if (opener.current?.isConnected || !heading.current) return
          event.preventDefault()
          focusElement(heading.current, { quiet: true })
        }}
      />
    </section>
  )
}

/** In the Inbox: the next step, as one line that does not count. */
export function LeavingLidarrLine() {
  const { t } = useTranslation('admin')
  const leaving = useLeaving()
  if (!leaving) return null
  return (
    <section
      aria-label={t('leaving.title')}
      className="mt-7 flex flex-wrap items-center gap-x-4 gap-y-1 px-1 text-sm text-text-2"
    >
      <p>{t('leaving.line', { step: t(`leaving.steps.${leaving.next.step.step}.title`) })}</p>
      <Button asChild size="sm" variant="ghost" className="-ml-3 sm:ml-0">
        <Link to="/admin/media/categories/music">{t('leaving.lineTo')}</Link>
      </Button>
    </section>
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
      return t('leaving.steps.wishlist.done')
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

/** Whether there is something to do about a step now. */
function hasWhere(step: LeavingStep['step'], standing: Standing, state: LeavingLidarrState) {
  // Also when it is done: there it can be taken back.
  if (step === 'watched_artists') return state.lidarr.length > 0
  return standing !== 'done' && standing !== 'blocked'
}

const WHERE = {
  music_server: MUSIC_SERVER,
  adapters: OWN_SERVICES,
  sorter: SORTER,
  first_album: OPEN_MUSIC,
  open_albums: OPEN_ALBUMS,
  remove_lidarr: '/admin/media/services',
} as const

/** Where a step is done. */
function Where({
  step,
  primary = false,
  onArtists,
}: {
  step: LeavingStep['step']
  primary?: boolean
  onArtists: (button: HTMLElement) => void
}) {
  const { t } = useTranslation('admin')
  const look = primary
    ? ({ variant: 'primary', className: 'self-start' } as const)
    : ({ variant: 'ghost', size: 'sm', className: 'max-sm:-ml-3.5' } as const)
  // Done for whoever sees this (`useLeaving`).
  if (step === 'wishlist') return null
  if (step === 'watched_artists') {
    return (
      <Button {...look} onClick={(event) => onArtists(event.currentTarget)}>
        {t('leaving.artists.open')}
      </Button>
    )
  }
  return (
    <Button asChild {...look}>
      <Link to={WHERE[step]}>{t(`leaving.steps.${step}.to`)}</Link>
    </Button>
  )
}
