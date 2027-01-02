import type { TFunction } from 'i18next'
import { CheckIcon } from 'lucide-react'
import { Popover as PopoverPrimitive } from 'radix-ui'
import { type CSSProperties, type ReactNode, useEffect, useId, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'

import type { components } from '@/api/schema'
import { InBrowser, OpenInAnchor, useOpenTargets } from '@/components/OpenIn'
import { StateChip } from '@/components/StateChip'
import { TechnicalDetails } from '@/components/TechnicalDetails'
import {
  type BeadStep,
  beadWork,
  lineFill,
  useBeadsTurn,
  useOutOfSight,
  workingJourney,
} from '@/lib/beads'
import { formatDateTime, formatDayMonth, formatTime } from '@/lib/format'
import { memberLine } from '@/lib/memberLine'
import {
  focusStep,
  type Journey,
  type JourneyStep,
  journeyState,
  memberStepState,
  stateLabel,
  stateWord,
  stepState,
} from '@/lib/states'
import { LAYER_MOTION } from '@/lib/motion'
import { useEdgePadding } from '@/lib/safeArea'
import { cn } from '@/lib/utils'

export type { Journey, JourneyStep }
type OpenInLink = components['schemas']['OpenInLink']

/** One unit's journey: the movie (`season` and `album` absent), one season or one album. */
export type UnitJourney = components['schemas']['UnitJourney']

/**
 * Anything with a journey of one unit: a `UnitJourney`, or a request item (its `album` is the
 * album itself rather than its id).
 */
export type JourneyUnit = {
  season?: number | null
  album?: string | { id: string } | null
  /** Music request items: where this album can be listened to. */
  openIn?: OpenInLink[]
  journey: Journey
}

/** The release-group id of a unit's album, if it is one. */
function albumOf(unit: JourneyUnit): string | null {
  if (unit.album == null) return null
  return typeof unit.album === 'string' ? unit.album : unit.album.id
}

/** Hover delay before the card opens, and grace period to move onto it. */
const OPEN_DELAY = 300
const CLOSE_DELAY = 150

/**
 * A status chip that opens its journey: on hover after a short delay, on keyboard focus,
 * and on tap/click (touch has no hover). Escape or leaving closes it. Without journeys the
 * chip stays a plain chip. The steps come from the server; this only renders them.
 */
export function JourneyChip({
  children,
  title,
  units,
  admin = false,
  openIn = [],
  albums = {},
  listen = false,
}: {
  /** The status chip. */
  children: ReactNode
  /** Shown at the top of the card: the title (and kind). */
  title: string
  units: JourneyUnit[]
  admin?: boolean
  openIn?: OpenInLink[]
  /** Music: album titles by release-group id, heading each album's track. */
  albums?: Record<string, string>
  /** Listened to, not watched (a podcast; albums say so themselves). */
  listen?: boolean
}) {
  const { t } = useTranslation()
  const [open, setOpen] = useState(false)
  // Focus moves into the card only when it was opened on purpose (click, tap, Enter).
  const [focusCard, setFocusCard] = useState(false)
  const timer = useRef<number | undefined>(undefined)
  // The pointer that started the current press (`mouse`, `touch`, `pen`).
  const pointer = useRef<string | null>(null)
  const anchor = useRef<HTMLButtonElement>(null)
  const content = useRef<HTMLDivElement>(null)
  const contentId = useId()
  const edges = useEdgePadding(16)
  // Escape from inside the card hands focus back to the chip, which must not
  // reopen the card then.
  const returnFocus = useRef(false)
  const returning = useRef(false)

  const clear = () => window.clearTimeout(timer.current)
  const later = (next: boolean, delay: number) => {
    clear()
    timer.current = window.setTimeout(() => setOpen(next), delay)
  }
  useEffect(() => clear, [])

  if (units.length === 0) return <>{children}</>

  return (
    <PopoverPrimitive.Root
      open={open}
      onOpenChange={(next) => {
        clear()
        setOpen(next)
      }}
    >
      <PopoverPrimitive.Anchor asChild>
        <button
          type="button"
          aria-haspopup="dialog"
          aria-expanded={open}
          aria-controls={open ? contentId : undefined}
          // A 44 px hit area on touch layouts without moving the row (touch rule).
          className="relative cursor-pointer rounded-full max-lg:after:absolute max-lg:after:inset-x-0 max-lg:after:-inset-y-2.5"
          onPointerEnter={(e) => {
            if (e.pointerType === 'mouse') later(true, OPEN_DELAY)
          }}
          onPointerLeave={(e) => {
            if (e.pointerType === 'mouse') later(false, CLOSE_DELAY)
          }}
          ref={anchor}
          onPointerDown={(e) => {
            pointer.current = e.pointerType
          }}
          onFocus={(e) => {
            // Keyboard focus opens the card without moving focus into it; a click
            // focuses too, but the click itself decides.
            if (returning.current || !focusVisible(e.currentTarget)) return
            setFocusCard(false)
            setOpen(true)
          }}
          onClick={(e) => {
            // Stay inside whatever the chip sits in (a poster tile, a table row).
            e.stopPropagation()
            clear()
            const via = e.detail === 0 ? 'keyboard' : pointer.current
            pointer.current = null
            if (via === 'mouse') {
              // Keeps a card that hovering opened.
              setFocusCard(false)
              setOpen(true)
            } else if (via === 'keyboard') {
              // Enter or Space: open (also when focus opened it) and move into it, so
              // its links and reasons are reachable.
              setFocusCard(true)
              setOpen(true)
              window.requestAnimationFrame(() => content.current?.focus())
            } else {
              // Taps toggle.
              setFocusCard(true)
              setOpen((was) => !was)
            }
          }}
        >
          {children}
        </button>
      </PopoverPrimitive.Anchor>
      <PopoverPrimitive.Portal>
        <PopoverPrimitive.Content
          side="top"
          align="center"
          sideOffset={8}
          collisionPadding={edges}
          ref={content}
          id={contentId}
          tabIndex={-1}
          aria-label={t('journey.cardLabel', { title })}
          onOpenAutoFocus={(e) => {
            if (!focusCard) e.preventDefault()
          }}
          onEscapeKeyDown={() => {
            returnFocus.current = content.current?.contains(document.activeElement) ?? false
          }}
          onCloseAutoFocus={(e) => {
            e.preventDefault()
            if (!returnFocus.current) return
            returnFocus.current = false
            returning.current = true
            anchor.current?.focus()
            returning.current = false
          }}
          // The chip toggles the card itself; pressing it is not "outside".
          onPointerDownOutside={(e) => {
            if (e.target instanceof Node && anchor.current?.contains(e.target)) e.preventDefault()
          }}
          onFocusOutside={(e) => {
            if (e.target instanceof Node && anchor.current?.contains(e.target)) e.preventDefault()
          }}
          onPointerEnter={(e) => {
            if (e.pointerType === 'mouse') clear()
          }}
          onPointerLeave={(e) => {
            if (e.pointerType === 'mouse') later(false, CLOSE_DELAY)
          }}
          onClick={(e) => e.stopPropagation()}
          className={cn(
            'z-50 max-h-(--radix-popover-content-available-height) w-[min(30rem,calc(100vw-2rem))] overflow-y-auto [--beads-ground:var(--color-night-2)] rounded-panel border border-line bg-night-2 p-4 text-text outline-hidden',
            LAYER_MOTION,
            'origin-(--radix-popover-content-transform-origin)',
          )}
        >
          <JourneyCard
            title={title}
            units={units}
            admin={admin}
            openIn={openIn}
            albums={albums}
            listen={listen}
          />
        </PopoverPrimitive.Content>
      </PopoverPrimitive.Portal>
    </PopoverPrimitive.Root>
  )
}

/** Focus that came from the keyboard (not a click or a tap). */
function focusVisible(element: Element): boolean {
  try {
    return element.matches(':focus-visible')
  } catch {
    // Engines without `:focus-visible`: treat focus as keyboard focus.
    return true
  }
}

/** The card's content: title, one track per unit, and what happens now. */
export function JourneyCard({
  title,
  units,
  admin = false,
  openIn = [],
  albums = {},
  layout = 'row',
  heading = true,
  explain = true,
  listen = false,
}: {
  title: string
  units: JourneyUnit[]
  admin?: boolean
  openIn?: OpenInLink[]
  albums?: Record<string, string>
  /** `column`: steps top to bottom, for narrow places (the detail view's request card). */
  layout?: 'row' | 'column'
  /** Show `title` on top (the request card has its own heading). */
  heading?: boolean
  /** Say what happens now; off where the page does (`JourneyNow`). */
  explain?: boolean
  /** Listened to, not watched (a podcast; albums say so themselves). */
  listen?: boolean
}) {
  const { t } = useTranslation()
  const byFollow = units.some((u) => u.journey.steps[0]?.note === 'by_follow')
  // A label follow names the label the album is new on.
  const onLabel = units
    .map((u) => u.journey.steps[0])
    .find((step) => step?.note === 'new_on_label')?.detail
  const single = units.length === 1
  const working = workingJourney(units.map((u) => u.journey))
  const turn = useBeadsTurn(working >= 0)
  // Albums of a music request each open on their own; one unit opens from the card.
  const cardLinks = openIn.length > 0 ? openIn : single ? (units[0]?.openIn ?? []) : []
  return (
    <div className={cn('flex flex-col gap-4', layout === 'row' && 'max-h-[70vh] overflow-y-auto')}>
      {heading && (
        <p className="type-display text-base leading-tight font-bold text-text">{title}</p>
      )}
      {byFollow && !admin && (
        <p className="-mt-2 text-sm text-text-3">
          {/* Albums come from an artist follow. */}
          {t('journey.byFollow', { context: units.some(albumOf) ? 'music' : undefined })}
        </p>
      )}
      {onLabel && (
        <p className="-mt-2 text-sm text-text-3">{t('journey.newOnLabel', { label: onLabel })}</p>
      )}
      {units.map((unit, i) => {
        const album = albumOf(unit)
        const runs = turn && i === working
        // Another title or request starts anew instead of moving on from the one before.
        const since = unit.journey.steps[0]?.at ?? ''
        return (
          <section
            key={`${title} ${album ?? unit.season ?? ''} ${since}`}
            className="flex flex-col gap-2.5"
          >
            {unit.season != null && !single && (
              <h3 className="type-label text-xs text-text-3">
                {t('journey.season', { number: unit.season })}
              </h3>
            )}
            {album != null && !single && (
              <h3 className="text-sm font-medium text-text-2">
                {albums[album] ?? t('journey.album')}
              </h3>
            )}
            {layout === 'column' ? (
              <TrackColumn journey={unit.journey} admin={admin} runs={runs} />
            ) : (
              <Track journey={unit.journey} admin={admin} runs={runs} />
            )}
            {!admin ? (
              <MemberNow journey={unit.journey} single={single} />
            ) : (
              explain &&
              (single || hasNews(unit.journey)) && (
                <JourneyNow journey={unit.journey} music={album != null || listen} />
              )
            )}
            {!single && openIn.length === 0 && isWatchable(unit.journey) && (
              <OpenInLinks links={unit.openIn ?? []} />
            )}
          </section>
        )
      })}
      {units.some((u) => isWatchable(u.journey)) && <OpenInLinks links={cardLinks} />}
    </div>
  )
}

function OpenInLinks({ links }: { links: OpenInLink[] }) {
  const { t } = useTranslation()
  const targets = useOpenTargets(links)
  if (links.length === 0) return null
  return (
    <div className="flex flex-wrap items-center gap-2">
      {targets.map((target) => (
        <OpenInAnchor
          key={target.url}
          to={target}
          className="inline-flex items-center rounded-full bg-polaris px-3.5 py-1.5 text-sm font-semibold text-polaris-ink"
        >
          {t('journey.openIn', { name: target.name })}
        </OpenInAnchor>
      ))}
      <InBrowser targets={targets} className="ml-1" />
    </div>
  )
}

const LIVE: JourneyStep['status'][] = ['current', 'warning', 'failed', 'ended']

/** A chip naming where a journey stands, for places without a state of their own (a season). */
export function JourneyStatusChip({
  journey,
  admin = false,
}: {
  journey: Journey
  admin?: boolean
}) {
  const state = journeyState(journey, { admin })
  return state ? <StateChip state={state} /> : null
}

function isWatchable(journey: Journey) {
  return journey.steps.some((s) => s.step === 'ready' && s.status !== 'upcoming')
}

/** Seasons show their sentence only when something is going on or wrong. */
function hasNews(journey: Journey) {
  return (
    journey.steps.some((s) => s.status !== 'done' && s.status !== 'upcoming') ||
    isWatchable(journey)
  )
}

function useNames(journey: Journey) {
  const { t } = useTranslation()
  return {
    // Music without a download service has sentences of its own: nothing need be downloading.
    context: journey.wishlist ? 'wishlist' : undefined,
    source: journey.source ?? t('downloadStage.someSource'),
    library: journey.library ?? t('downloadStage.someLibrary'),
  }
}

function useStepLabel(journey: Journey, admin: boolean) {
  const { t } = useTranslation()
  const names = useNames(journey)
  return (s: JourneyStep): string => {
    // Members read their three words, as everywhere.
    if (!admin || s.step === 'coming') return stateWord(memberStepState(s))
    // Where the journey stands reads exactly like the chip.
    if (LIVE.includes(s.status)) return stateLabel(stepState(s, journey))
    if (s.step === 'getting_it' && s.status === 'done') {
      return t('journey.step.getting_it_done', { context: names.context })
    }
    // A service the admin runs only reports: it is not named as the source.
    if (!journey.wishlist && (s.step === 'searching' || s.step === 'arriving')) {
      return t(`journey.adminStep.${s.step}`, names)
    }
    return t(`journey.step.${s.step}`)
  }
}

/** The way between two dots (drawn from centre to centre against the `<li>`) and the dot. */
function Bead({ steps, index }: { steps: BeadStep[]; index: number }) {
  const last = index + 1 === steps.length
  return (
    <>
      {!last && (
        <span aria-hidden className="beads-line">
          <span className="beads-fill" />
          <span className="beads-flow" />
        </span>
      )}
      <span aria-hidden className="beads-rail">
        <span className="beads-dot">{last && steps[index]?.step === 'ready' && <CheckIcon />}</span>
      </span>
    </>
  )
}

/** What a step's `<li>` tells the string of beads (`index.css`); `runs`: its loops may run. */
function beadProps(steps: JourneyStep[], index: number, runs: boolean) {
  const step = steps[index]
  return {
    'data-status': step?.status,
    'data-work': (runs && step && beadWork(step)) || undefined,
    style: { '--fill': lineFill(steps, index) } as CSSProperties,
  }
}

/**
 * By place, not by step: "searching" turns into "downloading" on the same dot. "Ready" stays itself,
 * since the steps get one fewer when it is reached.
 */
function beadKey(step: JourneyStep, index: number) {
  return step.step === 'ready' ? 'ready' : index
}

type TrackProps = {
  journey: Journey
  admin: boolean
  /** This string is the one that moves while work is under way. */
  runs: boolean
}

/** The steps left to right: dot and line, label and time. */
function Track({ journey, admin, runs }: TrackProps) {
  const { t } = useTranslation()
  const label = useStepLabel(journey, admin)
  const [ref, paused] = useOutOfSight<HTMLOListElement>(runs)
  const steps = journey.steps
  return (
    <ol ref={ref} data-layout="row" data-paused={paused || undefined} className="beads flex">
      {steps.map((s, i) => {
        const reached = s.status !== 'upcoming'
        const live = LIVE.includes(s.status)
        return (
          <li
            key={beadKey(s, i)}
            {...beadProps(steps, i, runs)}
            aria-current={s.status === 'current' || s.status === 'warning' ? 'step' : undefined}
            className="flex min-w-0 flex-1 flex-col items-center gap-1.5 text-center"
          >
            <Bead steps={steps} index={i} />
            <span
              className={cn(
                'px-0.5 text-xs leading-tight',
                live ? 'font-semibold text-text' : reached ? 'text-text-2' : 'text-text-3',
              )}
            >
              {label(s)}
              <span className="sr-only"> ({t(`journey.status.${s.status}`)})</span>
            </span>
            {s.at ? (
              <time dateTime={s.at} className="type-data text-[11px] leading-tight text-text-3">
                {formatDayMonth(s.at)}
                <br />
                {formatTime(s.at)}
              </time>
            ) : (
              live &&
              s.status !== 'failed' &&
              s.status !== 'ended' && (
                <span className="text-[11px] leading-tight text-text-3">{t('journey.now')}</span>
              )
            )}
            {s.actor && (
              <span className="text-[11px] leading-tight text-text-3">
                {t('journey.by', { name: s.actor })}
              </span>
            )}
          </li>
        )
      })}
    </ol>
  )
}

/** The steps top to bottom: dot and line on the left, label and time beside them. */
function TrackColumn({ journey, admin, runs }: TrackProps) {
  const { t } = useTranslation()
  const label = useStepLabel(journey, admin)
  const [ref, paused] = useOutOfSight<HTMLOListElement>(runs)
  const steps = journey.steps
  return (
    <ol
      ref={ref}
      data-layout="column"
      data-paused={paused || undefined}
      className="beads flex flex-col"
    >
      {steps.map((s, i) => {
        const reached = s.status !== 'upcoming'
        const live = LIVE.includes(s.status)
        return (
          <li
            key={beadKey(s, i)}
            {...beadProps(steps, i, runs)}
            aria-current={s.status === 'current' || s.status === 'warning' ? 'step' : undefined}
            // The type of the label: the dot sits in the middle of its first line.
            className="flex gap-3 pb-4.5 text-sm leading-snug last:pb-0"
          >
            <Bead steps={steps} index={i} />
            <span className="flex min-w-0 flex-1 flex-wrap items-baseline justify-between gap-x-3">
              <span
                className={cn(
                  'text-sm leading-snug',
                  live ? 'font-semibold text-text' : reached ? 'text-text-2' : 'text-text-3',
                )}
              >
                {label(s)}
                <span className="sr-only"> ({t(`journey.status.${s.status}`)})</span>
                {s.actor && (
                  <span className="ml-1.5 text-xs text-text-3">
                    {t('journey.by', { name: s.actor })}
                  </span>
                )}
              </span>
              {s.at ? (
                <time dateTime={s.at} className="type-data text-xs text-text-3">
                  {formatDayMonth(s.at)} {formatTime(s.at)}
                </time>
              ) : (
                live &&
                s.status !== 'failed' &&
                s.status !== 'ended' && (
                  <span className="text-xs text-text-3">{t('journey.now')}</span>
                )
              )}
            </span>
          </li>
        )
      })}
    </ol>
  )
}

/** Admins: how often an album was searched without a result, and when next or why not. */
function notFoundText(
  { searches, lastAt, nextAt, stopped, failing }: NonNullable<JourneyStep['notFound']>,
  source: string,
  t: TFunction,
): string {
  const soFar = t('journey.adminExplain.not_found', {
    count: searches,
    last: formatDateTime(lastAt),
  })
  if (stopped) return `${soFar} ${t(`journey.adminExplain.search_${stopped}`, { source })}`
  const sentences = [soFar]
  if (failing) sentences.push(t('journey.adminExplain.search_failing', { source }))
  if (nextAt) {
    sentences.push(
      new Date(nextAt).getTime() > Date.now()
        ? t('journey.adminExplain.search_next', { next: formatDateTime(nextAt) })
        : t('journey.adminExplain.search_due'),
    )
  }
  return sentences.join(' ')
}

/**
 * Members: what the three words above leave out, if anything, and why it was refused. A single one
 * on its way also says that nobody has to look again.
 */
function MemberNow({ journey, single }: { journey: Journey; single: boolean }) {
  const { t } = useTranslation()
  const step = focusStep(journey)
  const coming = single && step?.step === 'coming' && step.status === 'current'
  const line = memberLine(journey) ?? (coming ? t('journey.line.coming') : null)
  if (!line && !step?.detail) return null
  const refused = step?.step === 'declined' || step?.step === 'revoked'
  return (
    <div className="flex flex-col gap-1 text-sm text-text-2">
      {line && <p>{line}</p>}
      {refused && step.detail && (
        <p className="border-l-2 border-bad pl-2.5 text-text">
          {t('journey.reason', { reason: step.detail })}
        </p>
      )}
    </div>
  )
}

/** Admins: one sentence on what happens now, plus the step's note, reason or source message. */
export function JourneyNow({
  journey,
  music = false,
  lead = false,
}: {
  journey: Journey
  /** An album or a podcast: listened to; ready in its library, or from the source's files without one. */
  music?: boolean
  /** It is what a page says first: larger, and the name of the state where there is no sentence. */
  lead?: boolean
}) {
  const { t } = useTranslation()
  const names = useNames(journey)
  const step = focusStep(journey)
  if (!step) return null
  const percent = step.progress != null ? Math.round(step.progress * 100) : null
  let sentence: string | null
  // Declined and revoked end red with a reason, not as "something went wrong".
  const refused = step.step === 'declined' || step.step === 'revoked'
  if (step.reported) {
    // A service of theirs said so, not Starr.
    sentence =
      step.reported.status === 'downloading' && percent != null
        ? t('journey.reported.downloadingPercent', { percent })
        : t(`journey.reported.${step.reported.status}`, names)
  } else if (step.status === 'failed' && !refused) {
    sentence = t('journey.adminExplain.failed', names)
  } else if (step.step === 'importing' && step.status === 'warning') {
    sentence = t('journey.adminExplain.importingStuck', names)
  } else if (step.step === 'downloading' && step.status === 'warning') {
    sentence = t('journey.adminExplain.downloadingWarning', names)
  } else if (step.step === 'downloading') {
    sentence =
      percent != null
        ? t(`journey.adminExplain.downloading`, { ...names, percent })
        : t(`journey.adminExplain.downloadingUnknown`, names)
  } else if (step.step === 'ready') {
    const ready = step.status === 'current' ? 'ready_partly' : 'ready'
    // Music reads "listen"; with a music library it names it, else the source has it.
    const inLibrary = journey.library != null || journey.wishlist
    const suffix = music ? (inLibrary ? '_music_in' : '_music') : ''
    sentence =
      journey.byWord && step.status !== 'current'
        ? t(`journey.adminExplain.byWord.${journey.byWord}`, names)
        : music && step.status === 'current' && step.tracks
          ? t('journey.adminExplain.ready_partly_tracks', {
              count: step.tracks.have,
              total: step.tracks.total,
              place: inLibrary ? names.library : names.source,
            })
          : t(`journey.adminExplain.${ready}${suffix}`, names)
  } else if (step.step === 'held') {
    sentence = t('journey.adminExplain.held', names)
  } else if (step.step === 'getting_it' || step.step === 'requested' || step.step === 'coming') {
    sentence = null
  } else if (step.note === 'awaiting_metadata') {
    sentence = t(`journey.adminExplain.awaiting_metadata`, { ...names, day: step.waitDay ?? 1 })
  } else if (step.note === 'trying_again') {
    sentence = t(`journey.adminExplain.trying_again`, names)
    if (step.nextAt) {
      const ahead = new Date(step.nextAt).getTime() > Date.now()
      sentence += ` ${
        ahead
          ? t('journey.adminExplain.try_next', { next: formatDateTime(step.nextAt) })
          : t('journey.adminExplain.try_due')
      }`
    }
  } else if (
    step.note === 'not_found_yet' ||
    step.note === 'not_found' ||
    step.note === 'unavailable'
  ) {
    sentence = step.notFound ? notFoundText(step.notFound, names.source, t) : null
  } else {
    sentence = t(`journey.adminExplain.${step.step}`, names)
  }
  return (
    <div className="flex flex-col gap-1 text-sm text-text-2">
      {(sentence || lead) && (
        <p className={cn(lead && 'text-base text-text')}>
          {sentence ?? stateLabel(stepState(step, journey))}
        </p>
      )}
      {step.note === 'request_again' && <p>{t('journey.line.request_again')}</p>}
      {/* Why a try did not work is the error of a program: only for who looks into it. */}
      {step.detail && step.note === 'trying_again' && <TechnicalDetails text={step.detail} />}
      {step.detail && step.note !== 'new_on_label' && step.note !== 'trying_again' && (
        <p
          className={cn(
            'border-l-2 pl-2.5 text-text',
            step.status === 'failed'
              ? 'border-bad'
              : step.status === 'warning'
                ? 'border-warn'
                : 'border-line',
          )}
        >
          {refused ? t('journey.reason', { reason: step.detail }) : step.detail}
        </p>
      )}
      {step.reported && (
        <p className="text-text-3">
          {t('journey.reported.at', { when: formatDateTime(step.reported.at) })}
        </p>
      )}
    </div>
  )
}
