import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import { toast } from 'sonner'

import { useApiErrorMessage } from '@/api/errors'
import { useDiscoverCategories } from '@/api/discover'
import { useMyMixes } from '@/api/mixes'
import {
  type HistoryUpload,
  isUnderWay,
  type MyPlays,
  type PlayImport,
  type PlayServer,
  useDeletePlays,
  useEndImport,
  useHasListening,
  useHistoryUpload,
  useListeningSummary,
  useMyPlays,
  usePlayImport,
  usePlayServers,
} from '@/api/plays'
import { ConfirmDialog } from '@/components/ConfirmDialog'
import { DocsLink } from '@/components/DocsLink'
import { QueryError } from '@/components/QueryError'
import { Skeleton } from '@/components/Skeleton'
import { StatusChip } from '@/components/StatusChip'
import { Button } from '@/components/ui/button'
import { UnsavedChangesGuard } from '@/components/UnsavedChanges'
import { formatLongDate, formatNumber } from '@/lib/format'
import { firstHeading, focusElement } from '@/lib/returnFocus'
import { NotFound } from '@/pages/ErrorPage'

import { ExportPlays } from './listening/ExportPlays'
import { Figures } from './listening/Figures'
import { Opening } from './listening/Opening'
import { ImportProgress, Progress, SourceCard, usePlaysText } from './listening/parts'
import { Receiving } from './listening/Receiving'
import { ServerImport } from './listening/ServerImport'
import { SpotifyImport, type SpotifyStep, spotifyStep } from './listening/SpotifyImport'

/** How often to look for new plays: while an import adds them, and otherwise. */
const IMPORTING_MS = 10_000
const LISTENING_MS = 60_000

/**
 * "Your listening", the second tab of "For you": what the member's own listening history tells,
 * what is stored of it and how plays get in. Only for members with music, or with a history from
 * when they had it.
 */
export default function ListeningPage() {
  const { t } = useTranslation('member')
  const errorMessage = useApiErrorMessage()
  const has = useHasListening()
  // Once shown it stays: whoever deletes their history sees that it is gone, not a missing page.
  const [shown, setShown] = useState(false)
  if (has && !shown) setShown(true)
  const categories = useDiscoverCategories()
  const playImport = usePlayImport()
  const plays = useMyPlays({
    refetchInterval: isUnderWay(playImport.data) ? IMPORTING_MS : LISTENING_MS,
  })
  const summary = useListeningSummary(plays.data)
  const servers = usePlayServers()
  if (has === false && !shown) return <NotFound />
  const queries = [categories, plays, playImport, servers]
  const failed = queries.find((query) => query.isError && !query.data)
  const ready = shown && plays.data && playImport.data !== undefined && servers.data
  const canFollow = categories.data?.some((c) => c.category === 'music' && c.requestable)
  // Everything deleted: what was told before is gone at once.
  const hasPlays = !!plays.data && plays.data.plays > 0
  const told = (hasPlays && summary.data) || undefined
  return (
    <div className="flex max-w-5xl flex-col gap-14">
      {shown && told && told.plays > 0 ? (
        <Opening summary={told} />
      ) : (
        <header className="flex flex-col gap-1.5">
          <h2 className="type-display text-2xl font-bold text-text">{t('listening.title')}</h2>
          <p className="text-base text-text-2">{t('listening.description')}</p>
        </header>
      )}
      {failed ? (
        <QueryError
          message={errorMessage(failed.error)}
          onRetry={() => {
            for (const query of queries) void query.refetch()
          }}
        />
      ) : ready ? (
        <>
          {plays.data?.nothingArrives && <NothingArrives plays={plays.data} />}
          {told && told.plays > 0 && <Figures plays={plays.data as MyPlays} summary={told} />}
          {hasPlays && !summary.data && !summary.isError && (
            <div aria-busy>
              <span className="sr-only">{t('listening.figures.loading')}</span>
              <Skeleton className="h-72 w-full rounded-panel" />
            </div>
          )}
          {hasPlays && summary.isError && !told && (
            <QueryError
              message={errorMessage(summary.error)}
              onRetry={() => void summary.refetch()}
            />
          )}
          {hasPlays && canFollow && <FollowArtists />}
          <YourData
            plays={plays.data as MyPlays}
            playImport={playImport.data ?? null}
            servers={servers.data as PlayServer[]}
            canFollow={canFollow === true}
          />
        </>
      ) : (
        <div aria-busy className="flex flex-col gap-4">
          <span className="sr-only">{t('listening.loading')}</span>
          <Skeleton className="h-28 w-full" />
          <Skeleton className="h-24 w-full" />
          <Skeleton className="h-24 w-full" />
        </div>
      )}
    </div>
  )
}

/** No play has come in for long: the likely cause, for those who did listen. */
function NothingArrives({ plays }: { plays: MyPlays }) {
  const { t } = useTranslation('member')
  const last = plays.sources.find((from) => from.source === 'received')?.lastPlayedAt
  // Starr can't tell what was played while receiving was off.
  const since =
    last && plays.createdAt && Date.parse(plays.createdAt) > Date.parse(last)
      ? plays.createdAt
      : last
  return (
    <p className="max-w-prose rounded-card border border-line bg-night-1 p-5 text-base text-pretty text-text-2">
      {since
        ? t('listening.nothingArrives.since', { date: formatLongDate(since) })
        : t('listening.nothingArrives.yet')}
      {!plays.lastUsedAt && ` ${t('listening.nothingArrives.token')}`}
    </p>
  )
}

/** From what the member plays most to following it. */
function FollowArtists() {
  const { t } = useTranslation('member')
  return (
    <section
      aria-labelledby="follow-artists"
      className="flex flex-col gap-4 rounded-panel bg-night-1 p-6 sm:flex-row sm:items-center sm:justify-between sm:gap-8"
    >
      <div className="flex min-w-0 flex-col gap-1.5">
        <h2 id="follow-artists" className="type-display text-2xl font-bold text-text">
          {t('followArtists.title')}
        </h2>
        <p className="max-w-prose text-base text-pretty text-text-2">
          {t('followArtists.offer.text')}
        </p>
      </div>
      <Button asChild className="self-start sm:self-center">
        <Link to="/for-you/artists">{t('followArtists.offer.button')}</Link>
      </Button>
    </section>
  )
}

function YourData({
  plays,
  playImport,
  servers,
  canFollow,
}: {
  plays: MyPlays
  playImport: PlayImport | null
  servers: PlayServer[]
  /** The member can follow artists: offered where an import has ended. */
  canFollow: boolean
}) {
  const { t } = useTranslation('member')
  const errorMessage = useApiErrorMessage()
  const upload = useHistoryUpload()
  const end = useEndImport()
  const remove = useDeletePlays()
  const mixes = useMyMixes()
  const playsText = usePlaysText()
  const [spotify, setSpotify] = useState<SpotifyStep | null>(null)
  const [server, setServer] = useState(false)
  const [stopping, setStopping] = useState(false)
  const [deleting, setDeleting] = useState(false)
  const uploading = upload.upload.phase === 'sending' || upload.upload.phase === 'checking'
  const underWay = isUnderWay(playImport)
  const failed = (error: unknown) => void toast.error(errorMessage(error))

  return (
    <section aria-labelledby="your-data" className="flex flex-col gap-6">
      {/* Once the file is there, Starr checks it without this page. */}
      {upload.upload.phase === 'sending' && (
        <UnsavedChangesGuard
          when
          samePageIsSafe
          title={t('listening.leaveUpload.title')}
          description={t('listening.leaveUpload.text')}
        />
      )}
      <h2 id="your-data" className="type-display text-2xl font-bold text-text">
        {t('listening.data.title')}
      </h2>
      <Totals plays={plays} />
      <DocsLink topic="listening" className="-mt-2" />
      <ul aria-label={t('listening.data.ways')} className="grid gap-4">
        <Receiving plays={plays} />
        <SpotifyCard
          plays={plays}
          playImport={playImport}
          upload={upload}
          onOpen={setSpotify}
          canFollow={canFollow}
          onStop={() => setStopping(true)}
          onDiscard={() =>
            playImport &&
            end.mutate(playImport, {
              // The button that had the focus goes with the upload.
              onSuccess: () => {
                const heading = firstHeading()
                if (heading) focusElement(heading, { quiet: true })
              },
              onError: failed,
            })
          }
        />
        {(servers.length > 0 || playImport?.source === 'musicServer') && (
          <ServerCard
            servers={servers}
            playImport={playImport}
            blocked={underWay || uploading}
            onOpen={() => setServer(true)}
            canFollow={canFollow}
            onStop={() => setStopping(true)}
          />
        )}
      </ul>
      <ExportPlays plays={plays} playImport={playImport} />
      <div className="flex flex-col items-start gap-4 border-t border-line pt-6">
        <p className="max-w-prose text-base text-text-2">{t('listening.data.privacy')}</p>
        {plays.plays > 0 && (
          <Button onClick={() => setDeleting(true)}>{t('listening.delete.button')}</Button>
        )}
      </div>

      <SpotifyImport
        step={spotify}
        onStep={setSpotify}
        plays={plays}
        playImport={playImport}
        upload={upload}
      />
      <ServerImport
        open={server}
        onClose={() => setServer(false)}
        servers={servers}
        playImport={playImport}
        canFollow={canFollow}
      />
      <ConfirmDialog
        // Gone by itself when the import finishes first: there is nothing left to stop.
        open={stopping && underWay}
        onOpenChange={setStopping}
        title={t('listening.stop.title')}
        description={t(
          playImport?.source === 'musicServer' ? 'listening.stop.server' : 'listening.stop.spotify',
        )}
        confirmLabel={t('listening.stop.confirm')}
        pending={end.isPending}
        onConfirm={() =>
          playImport &&
          end.mutate(playImport, { onSuccess: () => setStopping(false), onError: failed })
        }
      />
      <ConfirmDialog
        open={deleting}
        onOpenChange={setDeleting}
        title={t('listening.delete.title')}
        description={t('listening.delete.text', { plays: playsText(plays.plays) })}
        confirmLabel={t('listening.delete.button')}
        pending={remove.isPending}
        onConfirm={() => {
          upload.cancel()
          remove.mutate(undefined, {
            onSuccess: () => {
              setDeleting(false)
              toast(t('listening.delete.done'))
            },
            onError: failed,
          })
        }}
      >
        {plays.receiving && (
          <p className="text-base text-text-2">{t('listening.delete.receiving')}</p>
        )}
        {mixes.data?.on && <p className="text-base text-text-2">{t('listening.delete.mixes')}</p>}
      </ConfirmDialog>
    </section>
  )
}

/** How much there is, from when to when, and where it came from. */
function Totals({ plays }: { plays: MyPlays }) {
  const { t } = useTranslation('member')
  const playsText = usePlaysText()
  const period = (from: string, to: string) => {
    const [first, last] = [formatLongDate(from), formatLongDate(to)]
    return first === last
      ? t('listening.data.day', { day: first })
      : t('listening.data.period', { from: first, to: last })
  }
  if (!plays.firstPlayedAt || !plays.lastPlayedAt) {
    return <p className="max-w-prose text-lg text-text-2">{t('listening.data.empty')}</p>
  }
  return (
    <div className="grid gap-x-12 gap-y-6 rounded-panel bg-night-1 p-6 md:grid-cols-2 md:items-center">
      <div className="flex flex-col gap-2">
        <p className="type-display text-3xl font-extrabold text-balance text-text">
          {playsText(plays.plays)}
        </p>
        <p className="text-base text-text-2">{period(plays.firstPlayedAt, plays.lastPlayedAt)}</p>
      </div>
      <dl className="divide-y divide-line">
        {plays.sources.map((from) => (
          <div
            key={from.source}
            className="flex items-baseline justify-between gap-4 py-3 first:pt-0 last:pb-0"
          >
            <dt className="text-base text-text">
              {t(`listening.source.${from.source}`)}
              <span className="block text-sm text-text-2">
                {period(from.firstPlayedAt, from.lastPlayedAt)}
              </span>
            </dt>
            <dd className="type-data text-base font-semibold text-text">
              {formatNumber(from.plays)}
            </dd>
          </div>
        ))}
      </dl>
    </div>
  )
}

/** The history from Spotify: what is awaited or running, and the one way on. */
function SpotifyCard({
  plays,
  playImport,
  upload,
  canFollow,
  onOpen,
  onStop,
  onDiscard,
}: {
  plays: MyPlays
  playImport: PlayImport | null
  upload: HistoryUpload
  canFollow: boolean
  onOpen: (step: SpotifyStep) => void
  onStop: () => void
  onDiscard: () => void
}) {
  const { t } = useTranslation('member')
  const playsText = usePlaysText()
  const title = t('listening.spotify.name')
  const mine = playImport?.source === 'spotify' ? playImport : null
  const resume = () => onOpen(spotifyStep(plays, playImport))
  const { phase } = upload.upload

  if (phase === 'sending' || phase === 'checking') {
    const sending = t(`listening.spotify.upload.${phase}`)
    return (
      <SourceCard
        title={title}
        chip={<StatusChip tone="info">{t('listening.spotify.chip.uploading')}</StatusChip>}
        actions={
          <Button onClick={() => onOpen('upload')}>{t('listening.spotify.upload.show')}</Button>
        }
      >
        {phase === 'sending' && <Progress value={upload.upload.sent} label={sending} />}
        <p>{t('listening.spotify.upload.keepOpen')}</p>
      </SourceCard>
    )
  }
  if (isUnderWay(mine) && mine) {
    return <UnderWay title={title} playImport={mine} onStop={onStop} />
  }
  if (phase === 'refused') {
    // Refused while the wizard was closed.
    return (
      <SourceCard
        title={title}
        chip={<StatusChip tone="bad">{t('listening.failed')}</StatusChip>}
        actions={<Button onClick={() => onOpen('upload')}>{t('listening.spotify.why')}</Button>}
      >
        <p>{t('listening.spotify.refused')}</p>
      </SourceCard>
    )
  }
  if (mine?.state === 'checked') {
    return (
      <SourceCard
        title={title}
        chip={<StatusChip tone="info">{t('listening.spotify.chip.checked')}</StatusChip>}
        actions={
          <>
            <Button variant="primary" onClick={resume}>
              {t('listening.continue')}
            </Button>
            <Button variant="ghost" onClick={onDiscard}>
              {t('listening.spotify.discard')}
            </Button>
          </>
        }
      >
        <p>{t('listening.spotify.checked', { plays: playsText(mine.plays) })}</p>
      </SourceCard>
    )
  }
  if (plays.spotifyRequestedAt) {
    return (
      <SourceCard
        title={title}
        chip={<StatusChip tone="info">{t('listening.spotify.chip.waiting')}</StatusChip>}
        actions={
          <Button variant="primary" onClick={resume}>
            {t('listening.continue')}
          </Button>
        }
      >
        <p>
          {t('listening.spotify.requestedOn', { date: formatLongDate(plays.spotifyRequestedAt) })}{' '}
          {t('listening.spotify.takesDays')}
        </p>
      </SourceCard>
    )
  }
  if (mine?.state === 'failed') {
    return (
      <SourceCard
        title={title}
        chip={<StatusChip tone="bad">{t('listening.failed')}</StatusChip>}
        actions={
          <Button onClick={() => onOpen('upload')}>{t('listening.spotify.uploadAgain')}</Button>
        }
      >
        <p>{t('listening.spotify.failed')}</p>
      </SourceCard>
    )
  }
  return (
    <SourceCard
      title={title}
      actions={
        <Button onClick={resume}>
          {t(plays.spotifyUntil ? 'listening.spotify.newer' : 'listening.spotify.get')}
        </Button>
      }
    >
      {plays.spotifyUntil ? (
        <p>{t('listening.spotify.until', { date: formatLongDate(plays.spotifyUntil) })}</p>
      ) : (
        <p>{t('listening.spotify.intro')}</p>
      )}
      <LastResult playImport={mine} canFollow={canFollow} />
    </SourceCard>
  )
}

/** The plays a music server recorded for an account of the member's. */
function ServerCard({
  servers,
  playImport,
  blocked,
  canFollow,
  onOpen,
  onStop,
}: {
  servers: PlayServer[]
  playImport: PlayImport | null
  /** Something else is being uploaded or imported. */
  blocked: boolean
  canFollow: boolean
  onOpen: () => void
  onStop: () => void
}) {
  const { t } = useTranslation('member')
  const mine = playImport?.source === 'musicServer' ? playImport : null
  const [only] = servers.length === 1 ? servers : []
  const title = only?.name ?? mine?.service?.name ?? t('listening.server.name')
  if (isUnderWay(mine) && mine) {
    return <UnderWay title={title} playImport={mine} onStop={onStop} />
  }
  const usable = servers.some((s) => !s.tooOld)
  const failed = mine?.state === 'failed'
  const name = mine?.service?.name ?? title
  return (
    <SourceCard
      title={title}
      chip={failed && <StatusChip tone="bad">{t('listening.failed')}</StatusChip>}
      actions={
        usable &&
        !blocked && (
          <Button onClick={onOpen}>
            {t(
              failed
                ? 'listening.server.retry'
                : mine
                  ? 'listening.server.another'
                  : 'listening.server.get',
            )}
          </Button>
        )
      }
    >
      {failed && (
        <>
          <p className="text-text">
            {t(`listening.server.failure.${mine.failure ?? 'other'}.heading`, { name })}
          </p>
          <p>{t(`listening.server.failure.${mine.failure ?? 'other'}.text`, { name })}</p>
        </>
      )}
      {!mine && <p>{t('listening.server.intro')}</p>}
      <LastResult playImport={mine} canFollow={canFollow} />
      {servers.length > 0 && !usable && <p>{t('listening.server.tooOld')}</p>}
      {usable && blocked && <p className="text-sm">{t('listening.server.blocked')}</p>}
    </SourceCard>
  )
}

/** An import that waits for its turn or runs, whatever its source. */
function UnderWay({
  title,
  playImport,
  onStop,
}: {
  title: string
  playImport: PlayImport
  onStop: () => void
}) {
  const { t } = useTranslation('member')
  return (
    <SourceCard
      title={title}
      chip={
        <StatusChip tone="info">
          {t(playImport.state === 'running' ? 'listening.importing' : 'listening.starting')}
        </StatusChip>
      }
      actions={<Button onClick={onStop}>{t('listening.stop.confirm')}</Button>}
    >
      <ImportProgress playImport={playImport} />
      <p>{t('listening.importingText')}</p>
    </SourceCard>
  )
}

/** "Last import on …: 61,950 new plays, 120 already there." */
function LastResult({
  playImport,
  canFollow,
}: {
  playImport: PlayImport | null
  canFollow: boolean
}) {
  const { t } = useTranslation('member')
  const playsText = usePlaysText()
  if (playImport?.state !== 'done' || !playImport.result || !playImport.finishedAt) return null
  const { added, alreadyThere, notStored, unreadable } = playImport.result
  const rest = (['alreadyThere', 'notStored', 'unreadable'] as const)
    .filter((key) => ({ alreadyThere, notStored, unreadable })[key] > 0)
    .map((key) =>
      t(`listening.last.${key}`, {
        count: { alreadyThere, notStored, unreadable }[key],
        number: formatNumber({ alreadyThere, notStored, unreadable }[key]),
      }),
    )
  return (
    <>
      <p className="text-sm">
        {t('listening.last.added', {
          date: formatLongDate(playImport.finishedAt),
          plays: playsText(added),
        })}{' '}
        {rest.join(' ')}
      </p>
      {canFollow && added > 0 && (
        <Link
          to="/for-you/artists"
          className="flex items-center self-start text-text underline decoration-text-3 underline-offset-4 transition-colors hover:decoration-text max-lg:min-h-11"
        >
          {t('followArtists.title')}
        </Link>
      )}
    </>
  )
}
