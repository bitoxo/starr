import { ChevronLeftIcon } from 'lucide-react'
import { useEffect, useMemo, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, useNavigationType, useParams } from 'react-router'

import { useApiErrorMessage } from '@/api/errors'
import {
  isThere,
  type MixTrack,
  type MyMix,
  type MyMixes,
  useMixTracks,
  useMyMixes,
  useTimeZoneForMixes,
} from '@/api/mixes'
import {
  type MixArtist,
  type MixStatementKind,
  unwantedOf,
  useMixStatements,
} from '@/api/mixStatements'
import { MotionRow } from '@/components/MotionRow'
import { QueryError } from '@/components/QueryError'
import { Skeleton } from '@/components/Skeleton'
import { Button } from '@/components/ui/button'
import { formatMinutes, formatNumber } from '@/lib/format'
import { mixPath } from '@/lib/mixes'
import { firstHeading, focusElement } from '@/lib/returnFocus'
import { type RowMotion, useRows } from '@/lib/rows'
import { OWN_PLACE } from '@/lib/scrollPlaces'
import { cn } from '@/lib/utils'
import { NotFound } from '@/pages/ErrorPage'

import { Keep } from './Keep'
import { AgainButton, KindSwitch, MixCover } from './parts'
import { TrackMenu, useTellMixes } from './statements'
import { useMixWords } from './words'

/** So many tracks before "Show all". */
const FIRST = 8

/** With fewer left than this, the server makes a mix anew (`MIN_LEFT` of the engine). */
const MIN_LEFT = 5

/** One mix: why it exists, and why each track is in it. */
export default function MixPage() {
  const { t } = useTranslation('member')
  const errorMessage = useApiErrorMessage()
  const { family, slot } = useParams()
  const { data, error, refetch } = useMyMixes()
  useTimeZoneForMixes(data)
  if (!data) {
    return error ? (
      <QueryError message={errorMessage(error)} onRetry={() => void refetch()} />
    ) : (
      <div aria-busy className="flex max-w-6xl flex-wrap gap-8">
        <span className="sr-only">{t('forYou.loading')}</span>
        <Skeleton className="size-55 rounded-card sm:size-65" />
        <Skeleton className="h-14 w-80 max-w-full self-end" />
      </div>
    )
  }
  const mix = data.mixes.find(
    (one) => one.family === family && (one.slot == null ? !slot : String(one.slot) === slot),
  )
  // Turned off as a whole there is no mix to speak of; "For you" says the rest.
  if (!mix || (!data.on && mix.state === 'off')) return <NotFound />
  return <Mix key={mixPath(mix)} mix={mix} mixes={data} />
}

function Mix({ mix, mixes }: { mix: MyMix; mixes: MyMixes }) {
  const { t } = useTranslation('member')
  const words = useMixWords()
  const query = useMixTracks(mix)
  const heading = useRef<HTMLHeadingElement>(null)
  // Opened from the overview: the focus goes to what was opened.
  const opened = useNavigationType() === 'PUSH'
  useEffect(() => {
    if (!opened || !heading.current) return
    focusElement(heading.current, { quiet: true })
  }, [opened])

  const there = isThere(mix)
  const available = mixes.availability === 'available'
  const title = mix.title ?? t(`forYou.family.${mix.family}.name`)
  const { tracks, remaking, remade, tell } = useTracksToTell(mix, query.tracks)
  const rests = !available && (mix.state === 'inApp' || mix.state === 'waiting')
  const state = rests
    ? t(`forYou.unavailable.${mixes.availability as 'noMusic'}`)
    : mix.state === 'inApp' && mix.delayed
      ? t('forYou.state.newerDelayed')
      : words.state(mix)
  const isRemaking = remaking && available && !mix.delayed
  const facts = [tracks && `${measure(tracks)}.`, ...words.when(mix, available)].filter(Boolean)
  const kind = mixes.mixes.filter(({ family }) => family === mix.family)

  /** How many tracks there are, and how long they take if that is known of all. */
  function measure(all: MixTrack[]): string {
    const held = all.filter(({ inLibrary }) => inLibrary)
    const count = t('forYou.meta.tracks', {
      count: held.length,
      number: formatNumber(held.length),
    })
    const lengths = held.map(({ durationMs }) => durationMs ?? 0)
    if (lengths.length === 0 || lengths.includes(0)) return count
    const ms = lengths.reduce((sum, length) => sum + length, 0)
    return t('forYou.meta.withLength', { tracks: count, length: formatMinutes(ms / 60_000) })
  }

  return (
    <div className="flex max-w-6xl flex-col gap-11">
      <div className="flex flex-col gap-4">
        <Link
          to="/for-you"
          state={{ mix: mixPath(mix), ...OWN_PLACE }}
          className="-ml-1 inline-flex h-11 items-center gap-1 self-start rounded-full pr-2 pl-1 text-base text-text-2 transition-colors hover:text-text"
        >
          <ChevronLeftIcon aria-hidden className="size-4" />
          {t('forYou.all')}
        </Link>
        <header className="flex flex-col gap-5 sm:flex-row sm:items-end sm:gap-8">
          <MixCover mix={mix} className="w-55 shrink-0 sm:w-65" />
          <div className="flex min-w-0 flex-col gap-3.5">
            <h1
              ref={heading}
              className="type-display text-3xl font-extrabold text-balance break-words text-text outline-none sm:text-4xl"
            >
              {title}
            </h1>
            {there && mix.about && (
              <p className="max-w-prose text-lg text-pretty text-text">{words.why(mix)}</p>
            )}
            {facts.length > 0 && (
              <p className="max-w-prose text-base text-pretty text-text-2">{facts.join(' ')}</p>
            )}
            {state && (
              <p role="status" className="max-w-prose text-base text-text-2">
                {state}
              </p>
            )}
            {there && (isRemaking || remade) && (
              <p role="status" className="max-w-prose text-base text-text">
                {t(isRemaking ? 'forYou.tell.remaking' : 'forYou.tell.remade')}
              </p>
            )}
            {there && (
              <Keep mix={mix} canKeep={available && !isRemaking && !!tracks && tracks.length > 0} />
            )}
            {(mix.state === 'letGo' || mix.state === 'deleted') && (
              <div>
                <AgainButton mix={mix} title={title} />
              </div>
            )}
          </div>
        </header>
      </div>
      {there && <Tracks mix={mix} query={query} tracks={tracks} onTell={tell} />}
      {mixes.on && (
        <KindSwitch
          mixes={kind}
          text={
            !kind.some(({ enabled }) => enabled)
              ? t(`forYou.family.${mix.family}.text`)
              : t(kind.length > 1 ? 'forYou.settings.offAll' : 'forYou.settings.off')
          }
          className="rounded-panel border border-line bg-night-1 px-5 py-3.5 sm:px-6"
        />
      )}
    </div>
  )
}

/** The place of a track's menu in its row. */
const MENU = 'max-md:col-start-3 max-md:row-start-1 md:col-start-4'
const NONE: MixTrack[] = []

const menuOf = (track: number) =>
  document.querySelector<HTMLElement>(`[data-track="${track}"] button`)

type Tell = (kind: MixStatementKind, track: MixTrack, artist: MixArtist) => void

/**
 * The tracks without those of artists the member doesn't want, from the moment they say so: the
 * server takes a while, longer if the music server doesn't answer. `remaking`: what is left is not
 * this mix any more, another one takes its place; `remade`: it did.
 */
function useTracksToTell(mix: MyMix, all: MixTrack[] | undefined) {
  const { data: said } = useMixStatements()
  const tellMixes = useTellMixes()
  const unwanted = useMemo(() => unwantedOf(said), [said])
  const tracks = useMemo(() => {
    const ids = new Set(unwanted.map(({ id }) => id))
    return all?.filter(({ artists }) => !artists.some(({ id }) => ids.has(id)))
  }, [all, unwanted])

  // All the member saw here since they first said something: a track beyond it is of another mix.
  const [seen, setSeen] = useState<ReadonlySet<number> | null>(null)
  // Where the focus goes when the menu it came from is gone with its track.
  const from = useRef<{ button: HTMLElement | null; near: number[] } | null>(null)
  useEffect(() => {
    if (!from.current || from.current.button?.isConnected) return
    if (document.activeElement !== document.body) return
    const button = from.current.near.map(menuOf).find((one) => one != null)
    const next = button ?? document.getElementById('mix-tracks') ?? firstHeading()
    from.current.button = next
    if (next) focusElement(next, { quiet: true })
  }, [tracks, mix.state])

  const tell: Tell = (kind, track, artist) => {
    if (kind === 'notThisArtist' && all && tracks) {
      setSeen(new Set([...(seen ?? []), ...all.map(({ id }) => id)]))
      const ids = tracks.map(({ id }) => id)
      const at = ids.indexOf(track.id)
      const near = [...ids.slice(at + 1), ...ids.slice(0, at).toReversed()]
      from.current = { button: menuOf(track.id), near }
    }
    tellMixes(kind, track, artist)
  }

  // The artist it is around, also as one of a duo that leads it: all by them is gone.
  const lead = mix.about?.kind === 'aroundArtist' ? mix.about.artist : null
  const byLead = (list: MixTrack[] | undefined) => !!list?.some(({ artist }) => artist === lead)
  const leadGone =
    lead != null && (unwanted.some(({ name }) => name === lead) || (byLead(all) && !byLead(tracks)))
  const left = tracks?.filter(({ inLibrary }) => inLibrary).length ?? 0
  return {
    tracks,
    tell,
    remaking: all?.length !== tracks?.length && (leadGone || left < MIN_LEFT),
    remade: seen != null && !!all?.some(({ id }) => !seen.has(id)),
  }
}

function Tracks({
  mix,
  query,
  tracks,
  onTell,
}: {
  mix: MyMix
  query: ReturnType<typeof useMixTracks>
  tracks: MixTrack[] | undefined
  onTell: Tell
}) {
  const { t } = useTranslation('member')
  const errorMessage = useApiErrorMessage()
  const [all, setAll] = useState(false)
  const list = useRef<HTMLOListElement>(null)
  const { error } = query
  const { data: told } = useMixStatements()
  // What the member says makes them change, so also one that moves up opens its place.
  const rows = useRows((all ? tracks : tracks?.slice(0, FIRST)) ?? NONE, ({ id }) => id, {
    // Not when the page has only just learned what they said before.
    scope: `${tracks !== undefined} ${told !== undefined} ${all}`,
    opens: () => true,
  })
  // The button that had the focus is gone: on to the first track it brought.
  useEffect(() => {
    const next = all && list.current?.children[FIRST]
    if (next instanceof HTMLElement) focusElement(next, { quiet: true })
  }, [all])
  return (
    <section aria-labelledby="mix-tracks" className="flex flex-col gap-4.5">
      <h2 id="mix-tracks" className="type-display text-2xl font-bold text-text outline-none">
        {t('forYou.tracks.title')}
      </h2>
      {tracks ? (
        <ol ref={list} className="border-b border-line">
          {rows.map(({ key, item, motion }, i) => (
            <Track
              key={key}
              // Of those that stay; one that leaves keeps its number.
              n={rows.slice(0, i).filter((row) => row.motion !== 'leaving').length + 1}
              track={item}
              mix={mix}
              motion={motion}
              onTell={onTell}
            />
          ))}
        </ol>
      ) : error ? (
        <QueryError message={errorMessage(error)} onRetry={() => void query.refetch()} />
      ) : (
        <div aria-busy className="flex flex-col gap-3">
          <span className="sr-only">{t('forYou.tracks.loading')}</span>
          {Array.from({ length: FIRST }, (_, n) => (
            <Skeleton key={n} className="h-13 w-full" />
          ))}
        </div>
      )}
      {!all && tracks && tracks.length > FIRST && (
        <Button className="self-start" onClick={() => setAll(true)}>
          {t('forYou.tracks.showAll', { number: formatNumber(tracks.length) })}
        </Button>
      )}
    </section>
  )
}

function Track({
  n,
  track,
  mix,
  motion,
  onTell,
}: {
  n: number
  track: MixTrack
  mix: MyMix
  motion: RowMotion
  onTell: Tell
}) {
  const { t } = useTranslation('member')
  const words = useMixWords()
  return (
    <MotionRow
      motion={motion}
      data-track={track.id}
      className="grid grid-cols-[1.5rem_minmax(0,1fr)_2.75rem] items-center gap-x-4.5 border-t border-line py-3 max-md:gap-x-3 md:grid-cols-[1.5rem_minmax(0,1fr)_minmax(0,1fr)_2.75rem]"
    >
      <span aria-hidden className="type-data text-right text-base text-text-3 max-md:self-start">
        {formatNumber(n)}
      </span>
      <span className="flex min-w-0 flex-col">
        <span className="text-base font-semibold break-words text-text">{track.title}</span>
        <span className="text-sm break-words text-text-2">{track.artist}</span>
      </span>
      <span className="min-w-0 text-sm text-text-2 max-md:col-start-2 md:text-base">
        {track.inLibrary
          ? track.reason && words.reason(track.reason, mix.about)
          : t('forYou.tracks.gone')}
      </span>
      {motion === 'leaving' ? (
        // The menu goes at once, and with it the focus on to the next track's.
        <span aria-hidden className={cn('size-10 max-lg:size-11', MENU)} />
      ) : (
        <TrackMenu
          track={track}
          onTell={(kind, artist) => onTell(kind, track, artist)}
          className={MENU}
        />
      )}
    </MotionRow>
  )
}
