import { CheckIcon, ChevronLeftIcon, HourglassIcon, MusicIcon, UserRoundXIcon } from 'lucide-react'
import { type ReactNode, useCallback, useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, useNavigationType } from 'react-router'
import { toast } from 'sonner'

import { useDiscoverCategories } from '@/api/discover'
import { useApiErrorMessage } from '@/api/errors'
import {
  type ArtistCandidate,
  type ArtistPick,
  type HeardArtist,
  useFollowArtists,
  useHeardArtists,
  useMatchArtists,
  usePendingPicks,
  usePickArtist,
} from '@/api/heardArtists'
import { useMyQuotas, useProfile } from '@/api/me'
import { useHasListening, useMyPlays } from '@/api/plays'
import { ActionButton } from '@/components/ActionButton'
import { EmptyState } from '@/components/EmptyState'
import { QueryError } from '@/components/QueryError'
import { Skeleton } from '@/components/Skeleton'
import { Button } from '@/components/ui/button'
import {
  canTick,
  PRESET_HOURS,
  type Preset,
  PRESETS,
  presetNames,
  sameArtistAs,
  tickedWith,
  toggled,
  whatFollows,
  withPicks,
} from '@/lib/followArtists'
import { formatNumber } from '@/lib/format'
import { focusElement } from '@/lib/returnFocus'
import { OWN_PLACE } from '@/lib/scrollPlaces'
import { toastsAbove } from '@/lib/toastsAbove'
import { cn } from '@/lib/utils'
import { NotFound } from '@/pages/ErrorPage'

import { ArtistRow } from './ArtistRow'
import { Progress } from './parts'

const FOLLOW_BUTTON = 'follow-artists'

/**
 * "Follow your artists": the artists the member plays most, to follow many of them in one go. Starr
 * finds out who the names are while the page is open; until then they can be ticked already.
 */
export default function FollowArtistsPage() {
  const { t } = useTranslation('member')
  const errorMessage = useApiErrorMessage()
  const has = useHasListening()
  const categories = useDiscoverCategories()
  const requestable = categories.data?.some((c) => c.category === 'music' && c.requestable)
  const artists = useHeardArtists()
  const plays = useMyPlays()
  const match = useMatchArtists()
  const heading = useRef<HTMLHeadingElement>(null)
  // Opened from another page: the focus goes to what was opened.
  const opened = useNavigationType() === 'PUSH'
  useEffect(() => {
    if (!opened || !heading.current) return
    focusElement(heading.current, { quiet: true })
  }, [opened])

  // Only now, with the page open, are names looked up outside Starr. Not before the list was read:
  // an answer from before the start would say that nothing is under way, and be the last one.
  const start = match.mutate
  const started = useRef(false)
  // What a visit before left in the cache may be from before an import.
  const isRead = artists.data !== undefined && artists.isFetchedAfterMount
  useEffect(() => {
    if (!requestable || !isRead || started.current) return
    started.current = true
    start()
  }, [requestable, isRead, start])

  if (has === false) return <NotFound />
  const queries = [categories, artists, plays]
  const failed = queries.find((query) => query.isError && !query.data)
  return (
    <div className="flex max-w-4xl flex-col gap-8">
      <div className="flex flex-col gap-4">
        <Link
          to="/for-you/listening"
          state={OWN_PLACE}
          className="-ml-1 inline-flex h-11 items-center gap-1 self-start rounded-full pr-2 pl-1 text-base text-text-2 transition-colors hover:text-text"
        >
          <ChevronLeftIcon aria-hidden className="size-4" />
          {t('listening.title')}
        </Link>
        <header className="flex flex-col gap-3">
          <h1
            ref={heading}
            className="type-display text-3xl font-extrabold text-balance text-text outline-none sm:text-4xl"
          >
            {t('followArtists.title')}
          </h1>
          {requestable && (
            <>
              <p className="max-w-prose text-lg text-pretty text-text-2">
                {t('followArtists.description')}
              </p>
              <p className="max-w-prose text-sm text-pretty text-text-3">
                {t('followArtists.lookup')}
              </p>
            </>
          )}
        </header>
      </div>
      {failed ? (
        <QueryError
          message={errorMessage(failed.error)}
          onRetry={() => {
            for (const query of queries) void query.refetch()
          }}
        />
      ) : requestable === false ? (
        <EmptyState
          icon={UserRoundXIcon}
          title={t('followArtists.unavailable.title')}
          description={t('followArtists.unavailable.text')}
        />
      ) : !artists.data || !isRead || !plays.data || !requestable ? (
        <div aria-busy className="flex flex-col gap-4">
          <span className="sr-only">{t('followArtists.loading')}</span>
          <Skeleton className="h-11 w-72 max-w-full" />
          {[0, 1, 2, 3, 4].map((i) => (
            <Skeleton key={i} className="h-14 w-full" />
          ))}
        </div>
      ) : artists.data.artists.length === 0 ? (
        plays.data.plays === 0 ? (
          <EmptyState
            icon={MusicIcon}
            title={t('followArtists.empty.title')}
            description={t('followArtists.empty.text')}
            action={
              <Button asChild>
                <Link to="/for-you/listening">{t('followArtists.empty.button')}</Link>
              </Button>
            }
          />
        ) : (
          <EmptyState
            icon={MusicIcon}
            title={t('followArtists.tooLittle.title')}
            description={t('followArtists.tooLittle.text')}
          />
        )
      ) : (
        <Choice
          artists={artists.data.artists}
          matching={
            artists.data.matching === 'idle' && (match.isPending || match.isIdle)
              ? 'running'
              : artists.data.matching
          }
          lookUpError={match.error}
          onLookUp={start}
        />
      )}
    </div>
  )
}

/** Artists in the order first shown, so nothing moves under the finger; new ones come last. */
function useStableOrder(artists: HeardArtist[]): HeardArtist[] {
  const [order, setOrder] = useState<string[]>([])
  const known = new Set(order)
  const added = artists.filter(({ name }) => !known.has(name)).map(({ name }) => name)
  if (added.length > 0) setOrder([...order, ...added])
  const byName = new Map(artists.map((artist) => [artist.name, artist]))
  return [...order, ...added].flatMap((name) => byName.get(name) ?? [])
}

function Choice({
  artists: stored,
  matching,
  lookUpError,
  onLookUp,
}: {
  artists: HeardArtist[]
  matching: 'idle' | 'running' | 'paused'
  lookUpError: Error | null
  onLookUp: () => void
}) {
  const { t } = useTranslation('member')
  const errorMessage = useApiErrorMessage()
  const latest = withPicks(stored, usePendingPicks())
  const artists = useStableOrder(latest)
  const [chosen, setChosen] = useState<ReadonlySet<string>>(new Set())
  /** Names whose "Which one?" is open. */
  const [asking, setAsking] = useState<ReadonlySet<string>>(new Set())
  /** Names settled on this page, with whom there was to choose from: they can be settled anew. */
  const [picked, setPicked] = useState<ReadonlyMap<string, ArtistCandidate[]>>(new Map())
  const [followed, setFollowed] = useState<{ created: number } | null>(null)
  const result = useRef<HTMLHeadingElement>(null)
  const { mutate: pick } = usePickArtist((error, { name, wasTicked }) => {
    toast.error(errorMessage(error))
    setChosen((names) => withName(names, name, wasTicked))
  })
  const follow = useFollowArtists()
  const terms = useTerms()

  const ticked = tickedWith(artists, chosen)
  const same = sameArtistAs(artists)
  const plan = whatFollows(artists, ticked)
  const able = artists.filter(canTick)
  const allFollowed = artists.every(({ following }) => following)
  const presets = PRESETS.filter((preset) => preset !== 'top50' || artists.length > 25)

  // The rows get the same functions at every render: with 200 of them only those that change
  // are drawn again.
  const now = useRef({ artists, ticked })
  useEffect(() => {
    now.current = { artists, ticked }
  })
  const toggle = useCallback(
    (name: string) => setChosen((names) => toggled(now.current.artists, names, name)),
    [],
  )
  const ask = useCallback(
    (name: string, open: boolean) => setAsking((names) => withName(names, name, open)),
    [],
  )
  const settle = useCallback(
    (choice: Omit<ArtistPick, 'wasTicked'>, offered: ArtistCandidate[]) => {
      const wasTicked = now.current.ticked.has(choice.name)
      setAsking((names) => withName(names, choice.name, false))
      setPicked((names) => new Map(names).set(choice.name, offered))
      // Whoever says who it is wants to follow them.
      setChosen((names) => withName(names, choice.name, choice.mbid !== null))
      pick({ ...choice, wasTicked })
    },
    [pick],
  )

  const isPreset = (preset: Preset) => {
    const names = tickedWith(artists, presetNames(latest, preset))
    return names.size > 0 && names.size === ticked.size && [...names].every((n) => ticked.has(n))
  }

  const followNow = () => {
    if (follow.isPending || !terms.isKnown || plan.mbids.length === 0) return
    follow.mutate(plan.mbids, {
      onSuccess: ({ created, alreadyFollowing }) => {
        // Nobody: the only pick did not work, which it has said itself.
        if (created + alreadyFollowing > 0) setFollowed({ created })
      },
      onError: (error) => toast.error(errorMessage(error)),
    })
  }
  // What came of it, where the eye and the screen reader go next.
  useEffect(() => {
    if (followed && result.current) focusElement(result.current)
  }, [followed])

  return (
    <div className="flex flex-col gap-6">
      {followed && (
        <Done ref={result} created={followed.created} rest={plan.open + plan.toChoose.length > 0} />
      )}
      {able.length === 0 && !followed && (
        <p className="flex items-center gap-2 text-lg text-text">
          {allFollowed && <CheckIcon aria-hidden className="size-5 shrink-0 text-ok" />}
          {t(allFollowed ? 'followArtists.allFollowed' : 'followArtists.nobodyLeft')}
        </p>
      )}
      <LookUp artists={artists} matching={matching} error={lookUpError} onLookUp={onLookUp} />
      <div className="flex flex-col gap-3">
        {able.length > 0 && (
          <div
            role="group"
            aria-label={t('followArtists.presets.label')}
            className="flex flex-wrap items-center gap-2"
          >
            {presets.map((preset) => (
              <Button
                key={preset}
                size="sm"
                aria-pressed={isPreset(preset)}
                className="aria-pressed:border-text"
                onClick={() => setChosen(presetNames(latest, preset))}
              >
                {t(`followArtists.presets.${preset}`, {
                  count: PRESET_HOURS,
                  number: formatNumber(PRESET_HOURS),
                })}
              </Button>
            ))}
            <Button
              size="sm"
              variant="ghost"
              // Keeps the focus it has when it did its work.
              aria-disabled={ticked.size === 0 || undefined}
              className="aria-disabled:opacity-50"
              onClick={() => setChosen(new Set())}
            >
              {t('followArtists.presets.clear')}
            </Button>
            {/* Up to 200 checkboxes lie between here and the button. */}
            <Button
              size="sm"
              className="sr-only focus:not-sr-only focus:inline-flex focus:h-8 focus:px-3.5 max-lg:focus:h-11"
              disabled={ticked.size === 0}
              onClick={() => document.getElementById(FOLLOW_BUTTON)?.focus()}
            >
              {t('followArtists.skip')}
            </Button>
          </div>
        )}
        <ul aria-label={t('followArtists.list')} className="border-t border-line">
          {artists.map((artist) => (
            <ArtistRow
              key={artist.name}
              artist={artist}
              ticked={ticked.has(artist.name)}
              sameAs={same.get(artist.name)}
              searching={artist.state === 'open' && matching === 'running'}
              asking={asking.has(artist.name)}
              picked={picked.get(artist.name)}
              onToggle={toggle}
              onAsk={ask}
              onPick={settle}
            />
          ))}
        </ul>
        {ticked.size > 0 && (
          <Bar
            plan={plan}
            terms={terms.text}
            pending={follow.isPending}
            ready={terms.isKnown}
            onFollow={followNow}
            onChoose={() => {
              const [name] = plan.toChoose
              if (name === undefined) return
              ask(name, true)
              // Once the choice is there.
              requestAnimationFrame(() =>
                document
                  .querySelector<HTMLElement>(`[data-choice="${CSS.escape(name)}"] button`)
                  ?.focus(),
              )
            }}
          />
        )}
      </div>
    </div>
  )
}

function withName(names: ReadonlySet<string>, name: string, within: boolean): ReadonlySet<string> {
  if (names.has(name) === within) return names
  const next = new Set(names)
  if (within) next.add(name)
  else next.delete(name)
  return next
}

/** How far looking up the names is. As high in every state, so the list below stays in place. */
function LookUp({
  artists,
  matching,
  error,
  onLookUp,
}: {
  artists: HeardArtist[]
  matching: 'idle' | 'running' | 'paused'
  error: Error | null
  onLookUp: () => void
}) {
  const { t } = useTranslation('member')
  const errorMessage = useApiErrorMessage()
  const box = useRef<HTMLDivElement>(null)
  const done = artists.filter(({ state }) => state !== 'open').length
  const all = artists.length
  let content: ReactNode
  if (done === all) {
    content = <p>{t('followArtists.progress.done')}</p>
  } else if (matching === 'running') {
    const text = t('followArtists.progress.running', {
      done: formatNumber(done),
      all: formatNumber(all),
    })
    content = (
      <>
        <p>{text}</p>
        <Progress value={done / all} label={text} />
      </>
    )
  } else if (matching === 'paused') {
    content = (
      <p className="flex items-start gap-2">
        <HourglassIcon aria-hidden className="mt-1 size-4 shrink-0 text-warn" />
        <span role="status">{t('followArtists.progress.paused')}</span>
      </p>
    )
  } else {
    content = (
      <div className="flex flex-wrap items-center justify-between gap-x-4 gap-y-1">
        <p>{error ? errorMessage(error) : t('followArtists.progress.stopped')}</p>
        <Button
          size="sm"
          onClick={() => {
            // The button goes; what comes instead stands here.
            box.current?.focus({ preventScroll: true })
            onLookUp()
          }}
        >
          {t('followArtists.progress.again')}
        </Button>
      </div>
    )
  }
  return (
    <div
      ref={box}
      tabIndex={-1}
      className="flex min-h-18 flex-col justify-center gap-2 text-base text-text-2 outline-none sm:min-h-12"
    >
      {content}
    </div>
  )
}

/** The one action, with what it does and what still keeps ticked names from being followed. */
function Bar({
  plan,
  terms,
  pending,
  ready,
  onFollow,
  onChoose,
}: {
  plan: ReturnType<typeof whatFollows>
  /** What becomes of the requests a follow makes. */
  terms: string | null
  pending: boolean
  /** Whether `terms` are known. */
  ready: boolean
  onFollow: () => void
  onChoose: () => void
}) {
  const { t } = useTranslation('member')
  const count = plan.mbids.length
  return (
    <div
      role="region"
      aria-label={t('followArtists.bar')}
      ref={toastsAbove}
      className="sticky bottom-[calc(var(--bar-room)+var(--spacing)*4)] z-20 mt-4 flex flex-col gap-2 rounded-card border border-line bg-night-2 p-3 sm:flex-row sm:p-4 sm:items-center sm:justify-between sm:gap-6"
    >
      <div className="flex min-w-0 flex-col gap-1 text-sm text-text-2">
        <p id={`${FOLLOW_BUTTON}-terms`}>
          {t('followArtists.lookback')} {terms}
        </p>
        <div className="flex flex-wrap items-center gap-x-4 empty:hidden">
          {plan.open > 0 && (
            <p className="text-text-3">
              {t('followArtists.open', { count: plan.open, number: formatNumber(plan.open) })}
            </p>
          )}
          {plan.toChoose.length > 0 && (
            <button
              type="button"
              onClick={onChoose}
              className="flex min-h-8 cursor-pointer items-center rounded-control text-text underline decoration-text-3 underline-offset-4 transition-colors hover:decoration-text max-lg:min-h-11"
            >
              {t('followArtists.toChoose', {
                count: plan.toChoose.length,
                number: formatNumber(plan.toChoose.length),
              })}
            </button>
          )}
        </div>
      </div>
      <ActionButton
        id={FOLLOW_BUTTON}
        variant="primary"
        aria-describedby={`${FOLLOW_BUTTON}-terms`}
        busy={pending}
        doing="saving"
        aria-disabled={!ready || count === 0 || undefined}
        className={cn(!pending && (!ready || count === 0) && 'opacity-50')}
        onClick={onFollow}
      >
        {count === 0
          ? t('followArtists.buttonNone')
          : t('followArtists.button', { count, number: formatNumber(count) })}
      </ActionButton>
    </div>
  )
}

/**
 * What becomes of the requests a follow makes: nothing to say when all of them are granted.
 * `isKnown`: until then nobody should follow.
 */
function useTerms(): { text: string | null; isKnown: boolean } {
  const { t } = useTranslation('member')
  const profile = useProfile()
  const quotas = useMyQuotas()
  const known = (text: string | null) => ({ text, isKnown: true })
  const mode = profile.data?.entitlements.find((e) => e.category === 'music')?.requestMode
  if (mode === 'approval') return known(t('followArtists.approval'))
  if (profile.isPending || quotas.isPending) return { text: null, isKnown: false }
  if (!profile.data || !quotas.data) return known(t('followArtists.maybe'))
  const quota = quotas.data.find((q) => q.category === 'music')
  if (!quota) return known(null)
  return known(
    t('followArtists.quota', {
      used: formatNumber(quota.used),
      units: t('allowance.ofUnits.music', { count: quota.limit }),
      period: t('allowance.period', { count: quota.days }),
    }),
  )
}

/** After following: what happened, what comes, and where the follows are. */
function Done({
  ref,
  created,
  rest,
}: {
  ref: React.Ref<HTMLHeadingElement>
  created: number
  rest: boolean
}) {
  const { t } = useTranslation('member')
  return (
    <section className="flex scroll-mt-20 flex-col items-start gap-3 rounded-panel border border-line bg-night-1 p-5 sm:p-6">
      <h2
        ref={ref}
        tabIndex={-1}
        className="type-display scroll-mt-24 text-2xl font-bold text-text outline-none"
      >
        {created === 0
          ? t('followArtists.done.already')
          : t('followArtists.done.title', { count: created, number: formatNumber(created) })}
      </h2>
      <div className="flex max-w-prose flex-col gap-2 text-base text-text-2">
        {created > 0 && <p>{t('followArtists.done.text')}</p>}
        {rest && <p>{t('followArtists.done.rest')}</p>}
        <p>{t('followArtists.done.unfollow')}</p>
      </div>
      <div className="flex flex-wrap gap-2">
        <Button asChild>
          <Link to="/discover/music">{t('followArtists.done.artists')}</Link>
        </Button>
        <Button asChild variant="ghost">
          <Link to="/requests">{t('followArtists.done.requests')}</Link>
        </Button>
      </div>
    </section>
  )
}
