import { ChevronLeftIcon } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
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
import { QueryError } from '@/components/QueryError'
import { Skeleton } from '@/components/Skeleton'
import { Button } from '@/components/ui/button'
import { formatMinutes, formatNumber } from '@/lib/format'
import { mixPath } from '@/lib/mixes'
import { focusElement } from '@/lib/returnFocus'
import { NotFound } from '@/pages/ErrorPage'

import { AgainButton, KindSwitch, MixCover } from './parts'
import { useMixWords } from './words'

/** So many tracks before "Show all". */
const FIRST = 8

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
  // Opened from the overview: from the top, with the focus on what was opened.
  const opened = useNavigationType() === 'PUSH'
  useEffect(() => {
    if (!opened || !heading.current) return
    window.scrollTo(0, 0)
    focusElement(heading.current, { quiet: true })
  }, [opened])

  const there = isThere(mix)
  const available = mixes.availability === 'available'
  const title = mix.title ?? t(`forYou.family.${mix.family}.name`)
  const { tracks } = query
  const rests = !available && (mix.state === 'inApp' || mix.state === 'waiting')
  const state = rests
    ? t(`forYou.unavailable.${mixes.availability as 'noMusic'}`)
    : mix.state === 'inApp' && mix.delayed
      ? t('forYou.state.newerDelayed')
      : words.state(mix)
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
          state={{ mix: mixPath(mix) }}
          className="-ml-1 inline-flex h-11 items-center gap-1 self-start rounded-full pr-2 pl-1 text-base text-text-2 hover:text-text"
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
              <p className="max-w-prose text-lg text-pretty text-text">{words.why(mix.about)}</p>
            )}
            {facts.length > 0 && (
              <p className="max-w-prose text-base text-pretty text-text-2">{facts.join(' ')}</p>
            )}
            {state && (
              <p role="status" className="max-w-prose text-base text-text-2">
                {state}
              </p>
            )}
            {(mix.state === 'letGo' || mix.state === 'deleted') && (
              <div>
                <AgainButton mix={mix} title={title} />
              </div>
            )}
          </div>
        </header>
      </div>
      {there && <Tracks mix={mix} query={query} />}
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

function Tracks({ mix, query }: { mix: MyMix; query: ReturnType<typeof useMixTracks> }) {
  const { t } = useTranslation('member')
  const errorMessage = useApiErrorMessage()
  const [all, setAll] = useState(false)
  const list = useRef<HTMLOListElement>(null)
  const { tracks, error } = query
  // The button that had the focus is gone: on to the first track it brought.
  useEffect(() => {
    const next = all && list.current?.children[FIRST]
    if (next instanceof HTMLElement) focusElement(next, { quiet: true })
  }, [all])
  return (
    <section aria-labelledby="mix-tracks" className="flex flex-col gap-4.5">
      <h2 id="mix-tracks" className="type-display text-2xl font-bold text-text">
        {t('forYou.tracks.title')}
      </h2>
      {tracks ? (
        <ol ref={list} className="border-b border-line">
          {(all ? tracks : tracks.slice(0, FIRST)).map((track, n) => (
            <Track key={n} n={n + 1} track={track} mix={mix} />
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

function Track({ n, track, mix }: { n: number; track: MixTrack; mix: MyMix }) {
  const { t } = useTranslation('member')
  const words = useMixWords()
  return (
    <li className="grid grid-cols-[1.5rem_minmax(0,1fr)] items-center gap-x-4.5 border-t border-line py-3 md:grid-cols-[1.5rem_minmax(0,1fr)_minmax(0,1fr)]">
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
    </li>
  )
}
