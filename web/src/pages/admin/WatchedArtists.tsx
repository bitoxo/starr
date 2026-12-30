import { CheckIcon, RefreshCwIcon, SearchIcon } from 'lucide-react'
import {
  memo,
  type ReactNode,
  type RefObject,
  useCallback,
  useEffect,
  useId,
  useRef,
  useState,
} from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'

import { useApiErrorMessage } from '@/api/errors'
import type { LeavingLidarrState } from '@/api/leavingLidarr'
import {
  useReadWatchedArtists,
  useSettleWatchedArtists,
  useWatchedArtists,
  type WatchedArtist,
  type WatchedArtists as Watched,
} from '@/api/watchedArtists'
import { ActionButton } from '@/components/ActionButton'
import { ConfirmDialog } from '@/components/ConfirmDialog'
import { ErrorNotice } from '@/components/members'
import { QueryError } from '@/components/QueryError'
import { Segmented } from '@/components/Segmented'
import { Skeleton } from '@/components/Skeleton'
import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import {
  Dialog,
  DialogBody,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'
import { announce } from '@/lib/announce'
import { FULL_ON_TOUCH } from '@/lib/dialogView'
import { formatDateTime, formatNumber, formatRelative } from '@/lib/format'
import { focusElement } from '@/lib/returnFocus'
import { serviceErrorKey } from '@/lib/services'
import { useNow } from '@/lib/useNow'
import { cn } from '@/lib/utils'

import { AdminDocsLink } from './AdminDocsLink'
import { FollowForMember, FollowResult, type Followed } from './FollowForMember'

type Lidarr = LeavingLidarrState['lidarr'][number]

const isDealtWith = ({ artists: a }: Lidarr) =>
  a.settledAt != null || (a.fetchedAt != null && a.left === 0)

/**
 * The step "Take over the artists": Lidarr finds new albums of the artists it watches by itself.
 * Before it goes, an admin has members follow those that matter and leaves the others on purpose.
 */
export function WatchedArtists({ lidarr }: { lidarr: Lidarr[] }) {
  const { t } = useTranslation('admin')
  const [open, setOpen] = useState(false)
  const [chosen, setChosen] = useState<number | null>(null)
  const heading = useRef<HTMLHeadingElement>(null)
  // Chosen once per opening, so that nothing changes under whoever finishes one of several.
  const id = (lidarr.find((l) => l.id === chosen) ?? lidarr[0])?.id
  if (id === undefined) return null
  return (
    <>
      <Button
        size="sm"
        variant="ghost"
        className="max-sm:-ml-3.5"
        onClick={() => {
          setChosen((lidarr.find((l) => !isDealtWith(l)) ?? lidarr[0])?.id ?? null)
          setOpen(true)
        }}
      >
        {t('leaving.artists.open')}
      </Button>
      <Dialog open={open} onOpenChange={setOpen}>
        <DialogContent
          onOpenAutoFocus={(event) => {
            event.preventDefault()
            heading.current?.focus()
          }}
          className={cn(
            // As high for a long list as for what a search leaves of it.
            'lg:max-w-[42rem] lg:p-8 lg:has-data-long-list:h-[min(48rem,calc(var(--safe-height)-48px))]',
            FULL_ON_TOUCH,
          )}
        >
          <DialogHeader>
            <DialogTitle ref={heading} tabIndex={-1} className="outline-none">
              {t('leaving.artists.title')}
            </DialogTitle>
          </DialogHeader>
          {lidarr.length > 1 && (
            <div className="shrink-0">
              <Segmented
                label={t('leaving.artists.which')}
                options={lidarr.map((l) => String(l.id))}
                value={String(id)}
                onChange={(value) => setChosen(Number(value))}
                render={(value) => lidarr.find((l) => String(l.id) === value)?.name ?? value}
              />
            </div>
          )}
          <ArtistsOf key={id} serviceId={id} heading={heading} />
        </DialogContent>
      </Dialog>
    </>
  )
}

/** What this is about. It scrolls with the list, which needs the room on a phone. */
function Intro() {
  const { t } = useTranslation('admin')
  return (
    <div className="flex flex-col gap-1.5">
      <DialogDescription>{t('leaving.artists.text')}</DialogDescription>
      <AdminDocsLink topic="leavingArtists" />
    </div>
  )
}

/** What one Lidarr watches: not read yet, not to be read, or the list. */
function ArtistsOf({
  serviceId,
  heading,
}: {
  serviceId: number
  heading: RefObject<HTMLElement | null>
}) {
  const { t } = useTranslation('admin')
  const errorMessage = useApiErrorMessage()
  const list = useWatchedArtists(serviceId)
  const read = useReadWatchedArtists(serviceId)
  const { reading } = read
  const data = list.data

  const wasReading = useRef(false)
  const failed = data?.error ?? (read.error && 'unavailable')
  useEffect(() => {
    if (wasReading.current && !reading && !failed) {
      announce(t('leaving.artists.readDone'))
      // The first read took its button along.
      if (document.activeElement === document.body && heading.current) focusElement(heading.current)
    }
    wasReading.current = reading
  }, [reading, failed, heading, t])

  if (!data) {
    return (
      <DialogBody className="flex-1">
        <Intro />
        {list.isError ? (
          <QueryError message={errorMessage(list.error)} onRetry={() => void list.refetch()} />
        ) : (
          <div aria-busy className="flex flex-col gap-3">
            <span className="sr-only">{t('leaving.artists.loading')}</span>
            <Skeleton className="h-11 w-full" />
            {[0, 1, 2, 3].map((i) => (
              <Skeleton key={i} className="h-10 w-full" />
            ))}
          </div>
        )}
      </DialogBody>
    )
  }

  const why = data.error
    ? t(serviceErrorKey(data.error), { defaultValue: t('services.errors.unknown') })
    : read.error && errorMessage(read.error)
  const problem = why && !reading && (
    <ErrorNotice>
      {t('leaving.artists.failed', { why })}
      {data.fetchedAt && ` ${t('leaving.artists.older')}`}
    </ErrorNotice>
  )
  if (data.fetchedAt) {
    return (
      <Choice
        serviceId={serviceId}
        heading={heading}
        data={data}
        problem={problem}
        reading={reading}
        onRead={() => read.mutate()}
      />
    )
  }
  return (
    <DialogBody className="flex-1">
      <Intro />
      {problem}
      <Settled serviceId={serviceId} data={data} heading={heading} />
      <p role="status" className="text-base text-text">
        {t(reading ? 'leaving.artists.reading' : 'leaving.artists.unread')}
      </p>
      <div className="flex flex-wrap gap-2">
        <ActionButton
          variant="primary"
          busy={reading}
          doing="loading"
          icon={<RefreshCwIcon aria-hidden />}
          onClick={() => read.mutate()}
        >
          {t('leaving.artists.read')}
        </ActionButton>
        {/* A Lidarr that no longer answers must not keep anybody from leaving it. */}
        {data.error && !data.settledAt && !reading && <LeaveRest serviceId={serviceId} />}
      </div>
    </DialogBody>
  )
}

const VIEWS = ['left', 'all'] as const
type View = (typeof VIEWS)[number]

/** From here on the dialog keeps its height while a search shortens the list. */
const LONG_LIST = 8

/** Rows with their key: artists without a MusicBrainz ID have only their place in the list. */
type Row = WatchedArtist & { key: string }

/** The list: choose artists, have a member follow them, leave the others. */
function Choice({
  serviceId,
  heading,
  data,
  problem,
  reading,
  onRead,
}: {
  serviceId: number
  heading: RefObject<HTMLElement | null>
  data: Watched
  problem: ReactNode
  reading: boolean
  onRead: () => void
}) {
  const { t } = useTranslation(['admin', 'common'])
  const now = useNow()
  const [view, setView] = useState<View>('left')
  const [query, setQuery] = useState('')
  const [ticked, setTicked] = useState<ReadonlySet<string>>(new Set())
  // As they were when asked: what is followed leaves the list before the dialog is done.
  const [asking, setAsking] = useState<Row[] | null>(null)
  const [followed, setFollowed] = useState<Followed | null>(null)
  // Once the rest is left, or that is taken back, the follow before it is old news.
  const [settledAt, setSettledAt] = useState(data.settledAt)
  if (settledAt !== data.settledAt) {
    setSettledAt(data.settledAt)
    setFollowed(null)
  }
  const footer = useRef<HTMLDivElement>(null)
  const selectAllId = useId()

  const rows: Row[] = data.artists.map((a, i) => ({ ...a, key: a.mbid ?? `${i}` }))
  const inView = rows.filter((a) => view === 'all' || a.followers === 0)
  const needle = query.trim().toLowerCase()
  const shown = inView.filter((a) => a.name.toLowerCase().includes(needle))
  const able = shown.filter((a) => !a.obstacle)
  const out = shown.filter((a) => a.obstacle)
  // What a search hides stays chosen: search, tick, search again. What the view hides does not.
  const chosen = inView.filter((a) => !a.obstacle && ticked.has(a.key))
  const chosenShown = able.filter((a) => ticked.has(a.key)).length
  const left = rows.filter((a) => !a.obstacle && a.followers === 0).length
  const canLeave = left > 0 && !data.settledAt

  const toggle = useCallback((key: string, on: boolean) => {
    setTicked((keys) => {
      const next = new Set(keys)
      if (on) next.add(key)
      else next.delete(key)
      return next
    })
  }, [])
  const toggleAll = (on: boolean) =>
    setTicked((keys) => {
      const next = new Set(keys)
      for (const { key } of able) {
        if (on) next.add(key)
        else next.delete(key)
      }
      return next
    })

  return (
    <>
      <DialogBody className="flex-1 gap-4" data-long-list={rows.length > LONG_LIST || undefined}>
        <Intro />
        {followed && <FollowResult followed={followed} />}
        {problem}
        <Settled serviceId={serviceId} data={data} heading={heading} />
        <div className="flex flex-wrap items-center justify-between gap-x-4 gap-y-1">
          <p className="text-sm text-text-2">
            <span role="status">{reading && t('leaving.artists.reading')}</span>
            {!reading && data.fetchedAt && (
              <time dateTime={data.fetchedAt} title={formatDateTime(data.fetchedAt)}>
                {t('leaving.artists.last', { when: formatRelative(data.fetchedAt, now) })}
              </time>
            )}
          </p>
          <ActionButton
            size="sm"
            busy={reading}
            doing="loading"
            icon={<RefreshCwIcon aria-hidden />}
            onClick={onRead}
          >
            {t('leaving.artists.again')}
          </ActionButton>
        </div>
        {rows.length === 0 ? (
          <p className="text-base text-text">{t('leaving.artists.none')}</p>
        ) : (
          <>
            {left === 0 && (
              <p className="flex items-center gap-2 text-base text-text">
                <CheckIcon aria-hidden className="size-4 shrink-0 text-ok" />
                {t(
                  out.length > 0
                    ? 'leaving.artists.allAbleFollowed'
                    : 'leaving.artists.allFollowed',
                )}
              </p>
            )}
            <div className="flex flex-col">
              <div className="sticky -top-1 z-10 flex flex-col gap-3 border-b border-line bg-night-2 pt-1 pb-2">
                <div className="flex flex-wrap items-center gap-3">
                  <div className="relative min-w-52 flex-1">
                    <SearchIcon
                      aria-hidden
                      className="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-text-3"
                    />
                    <input
                      type="search"
                      aria-label={t('leaving.artists.search')}
                      placeholder={t('leaving.artists.search')}
                      value={query}
                      onChange={(e) => setQuery(e.target.value)}
                      className="h-9 w-full rounded-full border border-line bg-night-1 pr-3 pl-9 text-sm text-text transition-colors placeholder:text-text-3 hover:border-text-3 max-lg:h-11"
                    />
                  </div>
                  <Segmented
                    label={t('leaving.artists.show')}
                    options={VIEWS}
                    value={view}
                    onChange={setView}
                    render={(v) => t(`leaving.artists.${v}`)}
                  />
                </div>
                {able.length > 0 && (
                  <div className="flex items-center justify-between gap-4">
                    <label className="flex min-h-9 cursor-pointer items-center gap-3.5 text-sm text-text-2 max-lg:min-h-11">
                      <Checkbox
                        aria-labelledby={selectAllId}
                        checked={
                          chosenShown === able.length ? true : chosenShown > 0 && 'indeterminate'
                        }
                        onCheckedChange={(on) => toggleAll(on === true)}
                      />
                      <span id={selectAllId}>
                        {t('leaving.artists.selectAll', { number: formatNumber(able.length) })}
                      </span>
                    </label>
                    {/* Hundreds of checkboxes lie between here and the buttons. */}
                    {(canLeave || chosen.length > 0) && (
                      <Button
                        size="sm"
                        className="sr-only focus:not-sr-only focus:inline-flex focus:h-8 focus:px-3.5 max-lg:focus:h-11"
                        onClick={() =>
                          footer.current
                            ?.querySelector<HTMLElement>('button:not([disabled])')
                            ?.focus()
                        }
                      >
                        {t('leaving.artists.skip')}
                      </Button>
                    )}
                    <p role="status" className="type-data text-sm text-text-2">
                      {t('common:table.selected', { count: chosen.length })}
                    </p>
                  </div>
                )}
              </div>
              {out.length > 0 && able.length > 0 && (
                <p className="py-2 text-sm text-text-3">
                  {t('leaving.artists.out', {
                    count: out.length,
                    number: formatNumber(out.length),
                  })}
                </p>
              )}
              {shown.length === 0 && needle ? (
                <p className="py-4 text-base text-text-2">
                  {t('leaving.artists.noMatch', { query: query.trim() })}
                </p>
              ) : (
                shown.length > 0 && (
                  <ul aria-label={t('leaving.artists.list')} className="divide-y divide-line">
                    {[...able, ...out].map(({ key, name, followers, obstacle }) => (
                      <ArtistRow
                        key={key}
                        id={key}
                        name={name}
                        // In the view of those nobody follows it goes without saying.
                        followers={view === 'all' ? followers : undefined}
                        obstacle={obstacle}
                        ticked={ticked.has(key)}
                        onToggle={toggle}
                      />
                    ))}
                  </ul>
                )
              )}
            </div>
          </>
        )}
      </DialogBody>
      <DialogFooter ref={footer}>
        {canLeave && (
          // With some ticked, "the rest" would seem to be the others.
          <LeaveRest serviceId={serviceId} left={left} disabled={chosen.length > 0} />
        )}
        <Button
          variant="primary"
          className="type-data"
          disabled={chosen.length === 0}
          onClick={() => setAsking(chosen)}
        >
          {chosen.length === 0
            ? t('leaving.artists.follow.none')
            : t('leaving.artists.follow.button', {
                count: chosen.length,
                number: formatNumber(chosen.length),
              })}
        </Button>
      </DialogFooter>
      <FollowForMember
        serviceId={serviceId}
        open={asking !== null}
        artists={asking ?? []}
        onClose={() => setAsking(null)}
        onFollowed={(result) => {
          setFollowed(result)
          // Those that could not be stored stay chosen, to try again.
          const again = result.results.filter((r) => r.obstacle === 'notStored')
          setTicked(new Set(again.map((r) => r.mbid)))
        }}
      />
    </>
  )
}

const ArtistRow = memo(function ArtistRow({
  id: key,
  name,
  followers,
  obstacle,
  ticked,
  onToggle,
}: Pick<WatchedArtist, 'name' | 'obstacle'> & {
  id: string
  followers?: number
  ticked: boolean
  onToggle: (key: string, on: boolean) => void
}) {
  const { t } = useTranslation('admin')
  const id = useId()
  return (
    // Hundreds of them: only those in view are laid out and drawn.
    <li className="[contain-intrinsic-size:auto_2.75rem] [content-visibility:auto]">
      <label
        className={cn(
          'flex min-h-11 items-center gap-3.5 py-1.5',
          obstacle ? 'text-text-3' : 'cursor-pointer text-text',
        )}
      >
        <Checkbox
          checked={ticked && !obstacle}
          disabled={obstacle != null}
          onCheckedChange={(on) => onToggle(key, on === true)}
          aria-labelledby={`${id}-name`}
          aria-describedby={`${id}-state`}
          // Clear of the bar above the list when the keyboard comes here.
          className="scroll-mt-32 scroll-mb-4"
        />
        <span id={`${id}-name`} className="min-w-0 flex-1 text-base break-words">
          {name}
        </span>
        <span id={`${id}-state`} className="max-w-[45%] shrink-0 text-right text-sm text-text-3">
          {obstacle
            ? t(`leaving.artists.obstacles.${obstacle}`)
            : followers === 0
              ? t('leaving.artists.nobody')
              : followers &&
                t('leaving.artists.followers', {
                  count: followers,
                  number: formatNumber(followers),
                })}
        </span>
      </label>
    </li>
  )
})

/** An admin is done with the artists: since when, what that means, and the way back. */
function Settled({
  serviceId,
  data,
  heading,
}: {
  serviceId: number
  data: Watched
  heading: RefObject<HTMLElement | null>
}) {
  const { t } = useTranslation('admin')
  const errorMessage = useApiErrorMessage()
  const settle = useSettleWatchedArtists(serviceId)
  const now = useNow()
  const box = useRef<HTMLParagraphElement>(null)
  const { settledAt } = data
  // Just settled: the button for it is gone, what came of it stands here. Taken back, this is gone.
  const before = useRef(settledAt)
  useEffect(() => {
    const target = settledAt ? box.current : heading.current
    if (Boolean(settledAt) !== Boolean(before.current) && target) focusElement(target)
    before.current = settledAt
  }, [settledAt, heading])
  if (!settledAt) return null
  return (
    <div className="flex flex-col items-start gap-3 rounded-card border border-line bg-night-1 px-4 py-3">
      <p
        ref={box}
        tabIndex={-1}
        className="flex items-start gap-2 text-sm text-text-2 outline-none"
      >
        <CheckIcon aria-hidden className="mt-0.5 size-4 shrink-0 text-ok" />
        {t('leaving.artists.rest.done', {
          when: formatRelative(settledAt, now),
          name: data.settledBy,
        })}
      </p>
      <ActionButton
        size="sm"
        busy={settle.isPending}
        onClick={() =>
          settle.mutate(false, { onError: (error) => toast.error(errorMessage(error)) })
        }
      >
        {t('leaving.artists.rest.takeBack')}
      </ActionButton>
    </div>
  )
}

/** "Done with the rest": `left` of them, or without knowing them when Lidarr can't be read. */
function LeaveRest({
  serviceId,
  left,
  disabled,
}: {
  serviceId: number
  left?: number
  disabled?: boolean
}) {
  const { t } = useTranslation('admin')
  const errorMessage = useApiErrorMessage()
  const settle = useSettleWatchedArtists(serviceId)
  const [asking, setAsking] = useState(false)
  return (
    <>
      <Button variant="ghost" disabled={disabled} onClick={() => setAsking(true)}>
        {t(
          left === undefined ? 'leaving.artists.rest.buttonUnread' : 'leaving.artists.rest.button',
        )}
      </Button>
      <ConfirmDialog
        open={asking}
        onOpenChange={setAsking}
        title={t('leaving.artists.rest.title')}
        description={
          left === undefined
            ? t('leaving.artists.rest.textUnread')
            : t('leaving.artists.rest.text', { count: left, number: formatNumber(left) })
        }
        confirmLabel={t('leaving.artists.rest.confirm')}
        tone="primary"
        pending={settle.isPending}
        onConfirm={() =>
          settle.mutate(true, {
            onError: (error) => {
              setAsking(false)
              toast.error(errorMessage(error))
            },
          })
        }
      >
        <p className="text-sm text-text-2">{t('leaving.artists.rest.undo')}</p>
      </ConfirmDialog>
    </>
  )
}
