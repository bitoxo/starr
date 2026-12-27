import { useQueryClient } from '@tanstack/react-query'
import { ChevronDownIcon, PlayIcon } from 'lucide-react'
import {
  type CSSProperties,
  type PointerEvent,
  type RefObject,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from 'react'
import { createPortal } from 'react-dom'
import { useTranslation } from 'react-i18next'

import { isSquare, squareImage, tmdbImage } from '@/api/categories'
import { cachedMusicDetails, type TitleCard, useOpenIn } from '@/api/discover'
import { InBrowser, OpenInAnchor, useOpenTargets } from '@/components/OpenIn'
import { Cover } from '@/components/Poster'
import { QuickRequest } from '@/components/QuickRequest'
import { ProgressBar } from '@/components/RequestStatus'
import { Skeleton } from '@/components/Skeleton'
import { TitleFacts } from '@/components/TitleFacts'
import { Button } from '@/components/ui/button'
import { cssTime, useReducedMotion } from '@/lib/motion'
import { type Peek, type PeekFact, peekOf } from '@/lib/peek'
import type { PreviewAnchor } from '@/lib/preview'
import { safeInsets } from '@/lib/safeArea'
import { cardState, STATES, stateLabel, type StateTone, type StateView } from '@/lib/states'
import { sampleCoverTint } from '@/lib/tint'
import { cn } from '@/lib/utils'

/*
 * Preview card "Morph" (A3; pointer and keyboard focus): the cover itself turns into a landscape
 * card. Its area grows out of the cover's rectangle (clip-path), the poster flies (FLIP) to land as
 * a small poster over the backdrop's lower edge, the backdrop fades into the cover's flat tint (no
 * edge, no divider, no text on the image), and the cover's colour glows softly behind the card.
 * Closing runs the same way back, 0.7× as long. Albums, artists, labels and podcasts open
 * "Info-first" instead: no header image, the poster lands small at the top left beside kicker,
 * title and subtitle, and the card shows what is inside (`lib/peek.ts`). The card overlaps the
 * neighbours and stays 8 px inside the content area. It is `aria-hidden` and nothing in it takes
 * focus: keyboard and touch
 * users get the actions in the info strip. Reduced motion: a 120 ms cross-fade in place, nothing
 * flies or grows.
 */

/** Distance kept from the content area's edges. */
const MARGIN = 8
/** The glow's hard cap (also in `.preview-glow`). */
const GLOW = 0.5
/** Exits run 0.7× as long as entrances (design README A2). */
const EXIT = 0.7

/**
 * The motion tokens of `index.css` (design README A2), read where the animation starts: the
 * card animates through the Web Animations API, which takes numbers, not `var()`.
 */
function motion() {
  const css = getComputedStyle(document.documentElement)
  const ms = (name: string, fallback: number) => cssTime(css.getPropertyValue(name), fallback)
  const ease = (name: string, fallback: string) => css.getPropertyValue(name).trim() || fallback
  return {
    /** Small reveals: the backdrop, each text block (`--dur-2`). */
    reveal: ms('--dur-2', 200),
    /** The morph (`--dur-3`). */
    open: ms('--dur-3', 320),
    /** The glow arrives last and slowest (`--dur-4`). */
    glow: ms('--dur-4', 480),
    /** Reduced motion: the cross-fade (`--dur-1`). */
    fade: ms('--dur-1', 120),
    out: ease('--ease-out', 'cubic-bezier(0.2, 0.8, 0.2, 1)'),
    inOut: ease('--ease-in-out', 'cubic-bezier(0.65, 0, 0.35, 1)'),
  }
}

/** A landed movie or series poster's corners (the control radius). */
const POSTER_RADIUS = '6px'
/** A lane cover's corners (`rounded-card`): where the poster flies from, where a cover lands. */
const COVER_RADIUS = '10px'

/**
 * Card geometry: width, backdrop height (none Info-first) and the landed poster's size, place
 * and corners. Movies and series land a 2:3 poster over the backdrop's lower edge; the rest a
 * square cover (round for artists) at the top left.
 */
function geometry(infoFirst: boolean, round: boolean) {
  if (infoFirst) {
    return {
      width: 392,
      media: 0,
      poster: { w: 96, h: 96, top: 16 },
      radius: round ? '50%' : COVER_RADIUS,
    }
  }
  const width = 380
  const media = Math.round((width * 9) / 16)
  return {
    width,
    media,
    poster: { w: 76, h: 114, top: media - 114 * 0.58 },
    radius: POSTER_RADIUS,
  }
}

/** The cover inside a lane tile (the poster's image box, else the tile). */
function coverOf(el: HTMLElement): HTMLElement {
  return el.querySelector<HTMLElement>('button > span') ?? el
}

/** Whether the Web Animations API is there (not in jsdom). */
function canAnimate(el: Element | null): el is HTMLElement {
  return el instanceof HTMLElement && typeof el.animate === 'function'
}

export function PreviewCard({
  anchor,
  cardRef,
  closing,
  moved,
  requestable,
  onOpen,
  onLeave,
  onHold,
  onClose,
  onClosed,
}: {
  anchor: PreviewAnchor
  cardRef: RefObject<HTMLDivElement | null>
  /** Run the close animation, then call `onClosed`. */
  closing: boolean
  /** Changes when the cover moved under the card (the lane following focus): place it again. */
  moved: number
  requestable: boolean
  onOpen: (card: TitleCard) => void
  onLeave: (event: PointerEvent<HTMLElement>) => void
  onHold: () => void
  /** Close at once (before opening the detail view). */
  onClose: () => void
  onClosed: (id: number) => void
}) {
  const { t } = useTranslation('member')
  const reduced = useReducedMotion()
  const { card, el, keyboard } = anchor
  const square = isSquare(card.kind)
  // Movies and series keep their backdrop header; everything else opens Info-first.
  const infoFirst = card.kind !== 'movie' && card.kind !== 'series'
  const round = card.kind === 'artist'
  const geo = geometry(infoFirst, round)
  // Cached details as they are now (read once): the card's height is settled when it opens.
  const client = useQueryClient()
  const [cache] = useState(() => (infoFirst ? cachedMusicDetails(client, card) : {}))
  const peek = infoFirst ? peekOf(card, cache, t) : null
  // From the cover the lane already loaded: its tint (in memory only, design README A1) and its
  // picture, so the flying poster is the same image from the cache.
  const [art] = useState(() => {
    const img = el.querySelector('img')
    return {
      tint: img ? sampleCoverTint(img) : null,
      src: img ? img.currentSrc || img.src : null,
    }
  })
  const surface = useRef<HTMLDivElement>(null)
  const poster = useRef<HTMLDivElement>(null)
  const glow = useRef<HTMLDivElement>(null)
  const shadow = useRef<HTMLDivElement>(null)
  const media = useRef<HTMLSpanElement>(null)
  // The lane's cover is hidden while its morph is on show (the card's poster stands in).
  const hidden = useRef<HTMLElement | null>(null)
  // The entrance, so a close in mid-flight can run it back from where it is.
  const entrance = useRef<Animation[]>([])

  // Centre the card on the cover inside the content area (8 px from its edges, the first and
  // last covers too) and inside the viewport.
  // Measured layout, written straight to the card (no render in between, so the entrance below
  // starts from the placed card).
  const place = () => {
    const root = cardRef.current
    if (!root) return
    const rect = coverOf(el).getBoundingClientRect()
    const edges = safeInsets()
    const frame = document.getElementById('main')?.getBoundingClientRect()
    const minLeft = Math.max(frame?.left ?? 0, edges.left) + MARGIN
    const maxLeft =
      Math.min(frame?.right ?? Infinity, window.innerWidth - edges.right) - geo.width - MARGIN
    const left = Math.max(minLeft, Math.min(maxLeft, rect.left + rect.width / 2 - geo.width / 2))
    const top = Math.max(
      edges.top + MARGIN,
      Math.min(
        window.innerHeight - edges.bottom - root.offsetHeight - MARGIN,
        rect.top + rect.height / 2 - root.offsetHeight / 2,
      ),
    )
    root.style.left = `${left}px`
    root.style.top = `${top}px`
    root.style.visibility = 'visible'
  }

  // The cover moved (the lane or page scrolled to follow keyboard focus): follow it.
  useLayoutEffect(() => {
    if (moved > 0) place()
  }, [moved]) // eslint-disable-line react-hooks/exhaustive-deps

  // The FLIP start: the surface clipped to the cover's rectangle, the poster on the cover. A
  // cover of another shape (a dated 16:9 card) does not fly; its poster fades in in place.
  const flip = () => {
    const rect = coverOf(el).getBoundingClientRect()
    const box = surface.current?.getBoundingClientRect()
    const landed = poster.current?.getBoundingClientRect()
    if (!box || !landed) return null
    const scale = landed.width > 0 ? rect.width / landed.width : 1
    const ratio = (r: { width: number; height: number }) => (r.height > 0 ? r.width / r.height : 0)
    const [top, right, bottom, left] = [
      rect.top - box.top,
      box.right - rect.right,
      box.bottom - rect.bottom,
      rect.left - box.left,
    ].map((v) => Math.max(0, v))
    const inset = [top, right, bottom, left].map((v) => `${v.toFixed(1)}px`).join(' ')
    // Never below 0: a cover entirely outside the card clips the surface to nothing, and the
    // shadow must vanish with it, not flip over.
    const fraction = (whole: number, cut: number) =>
      whole > 0 ? Math.max(0, (whole - cut) / whole) : 1
    return {
      clip: `inset(${inset} round 10px)`,
      // The shadow's layer shrunk onto the same rectangle as the clip (a transform, so the
      // shadow grows with the area instead of appearing once the clip is gone).
      shadow: `translate(${left}px, ${top}px) scale(${fraction(box.width, left + right)}, ${fraction(box.height, top + bottom)})`,
      poster: `translate(${rect.left - landed.left}px, ${rect.top - landed.top}px) scale(${scale})`,
      flies: Math.abs(ratio(rect) - ratio(landed)) < 0.15,
    }
  }

  const showCover = () => {
    hidden.current?.style.removeProperty('opacity')
    hidden.current = null
  }
  // Whatever ends the card (closed, replaced, unmounted) brings the cover back, before the next
  // card of the same tile hides it again.
  useLayoutEffect(() => showCover, [])

  // Place, then the entrance.
  useLayoutEffect(() => {
    place()
    const root = cardRef.current
    if (!canAnimate(root)) return
    const m = motion()
    if (reduced) {
      entrance.current = [
        root.animate([{ opacity: 0 }, { opacity: 1 }], { duration: m.fade, fill: 'backwards' }),
      ]
      return
    }
    const start = flip()
    if (!start || !surface.current || !poster.current) return
    const cover = coverOf(el)
    cover.style.setProperty('opacity', '0')
    hidden.current = cover
    const timing: KeyframeAnimationOptions = { duration: m.open, easing: m.out, fill: 'backwards' }
    entrance.current = [
      surface.current.animate(
        [{ clipPath: start.clip }, { clipPath: 'inset(0px 0px 0px 0px round 16px)' }],
        timing,
      ),
      ...(shadow.current
        ? [shadow.current.animate([{ transform: start.shadow }, { transform: 'none' }], timing)]
        : []),
      start.flies
        ? poster.current.animate(
            [
              { transform: start.poster, borderRadius: round ? '50%' : COVER_RADIUS },
              { transform: 'none', borderRadius: geo.radius },
            ],
            timing,
          )
        : poster.current.animate([{ opacity: 0 }, { opacity: 1 }], timing),
      ...[
        media.current?.querySelector('img')?.animate([{ opacity: 0 }, { opacity: 1 }], {
          duration: m.reveal,
          delay: 60,
          fill: 'backwards',
        }),
        glow.current?.animate([{ opacity: 0 }, { opacity: GLOW }], {
          duration: m.glow,
          delay: 140,
          easing: m.out,
          fill: 'backwards',
        }),
      ].filter((a) => a !== undefined),
      // Text blocks stagger 40 ms each (A2), once the area has mostly grown.
      ...Array.from(root.querySelectorAll('[data-stagger]')).map((node, i) =>
        node.animate(
          [
            { opacity: 0, transform: 'translateY(8px)' },
            { opacity: 1, transform: 'none' },
          ],
          { duration: m.reveal, delay: 150 + i * 40, easing: m.out, fill: 'backwards' },
        ),
      ),
    ]
  }, []) // eslint-disable-line react-hooks/exhaustive-deps

  // Exit: the same way back, 0.7× as long. In mid-flight the entrance runs back from where it
  // is; once landed, a new morph goes to wherever the cover is now.
  useEffect(() => {
    if (!closing) return
    const root = cardRef.current
    if (!canAnimate(root)) {
      onClosed(anchor.id)
      return
    }
    const done = () => {
      showCover()
      onClosed(anchor.id)
    }
    const m = motion()
    const flying = entrance.current.some((a) => a.playState === 'running')
    if (flying && !reduced) {
      const [area] = entrance.current
      for (const a of entrance.current) {
        a.updatePlaybackRate(1 / EXIT)
        a.reverse()
      }
      area?.addEventListener('finish', done)
      return () => area?.removeEventListener('finish', done)
    }
    const start = hidden.current ? flip() : null
    if (!start || !surface.current || !poster.current) {
      const fade = root.animate([{ opacity: 1 }, { opacity: 0 }], {
        duration: Math.round(m.fade * EXIT),
        fill: 'forwards',
      })
      fade.onfinish = done
      return () => fade.cancel()
    }
    const timing: KeyframeAnimationOptions = {
      duration: Math.round(m.open * EXIT),
      easing: m.inOut,
      fill: 'forwards',
    }
    const parts = [
      ...Array.from(root.querySelectorAll('[data-stagger]')).map((node) =>
        node.animate([{ opacity: 1 }, { opacity: 0 }], {
          duration: Math.round(m.fade * EXIT),
          fill: 'forwards',
        }),
      ),
      glow.current?.animate([{ opacity: GLOW }, { opacity: 0 }], {
        duration: Math.round(m.reveal * EXIT),
        fill: 'forwards',
      }),
      start.flies
        ? poster.current.animate(
            [
              { transform: 'none' },
              { transform: start.poster, borderRadius: round ? '50%' : COVER_RADIUS },
            ],
            timing,
          )
        : poster.current.animate([{ opacity: 1 }, { opacity: 0 }], timing),
      shadow.current?.animate([{ transform: 'none' }, { transform: start.shadow }], timing),
    ]
    const area = surface.current.animate(
      [{ clipPath: 'inset(0px 0px 0px 0px round 16px)' }, { clipPath: start.clip }],
      timing,
    )
    area.onfinish = done
    return () => {
      area.cancel()
      for (const a of parts) a?.cancel()
    }
  }, [closing]) // eslint-disable-line react-hooks/exhaustive-deps

  const openDetails = () => {
    // Focus goes to the cover first, so closing the detail view returns there.
    el.querySelector<HTMLElement>('button')?.focus({ preventScroll: true })
    onClose()
    onOpen(card)
  }

  const backdrop = card.backdrop
    ? tmdbImage(card.backdrop, 'w780')
    : card.poster
      ? square
        ? squareImage(card.kind, card.poster, '500')
        : tmdbImage(card.poster, 'w342')
      : null

  const style: CSSProperties = {
    width: geo.width,
  }

  return createPortal(
    <div
      ref={cardRef}
      aria-hidden
      data-preview-card
      style={style}
      onPointerEnter={onHold}
      onPointerLeave={onLeave}
      // Nothing in the card takes focus: it is a preview, the info strip holds the actions.
      onMouseDown={(event) => event.preventDefault()}
      className="group/card invisible fixed z-50 text-text"
    >
      {/* The cover's colour, softly behind the card (colour from the title, behind it; A1). */}
      <div ref={glow} className="preview-glow">
        {backdrop && <img src={backdrop} alt="" decoding="async" />}
      </div>
      {/* The card's shadow, on its own layer: the surface's clip-path would cut a box-shadow
          off until the morph ends. It grows and shrinks with the area (see `flip`). */}
      <div
        ref={shadow}
        data-preview-shadow
        className="pointer-events-none absolute inset-0 origin-top-left rounded-panel shadow-[0_0_0_1px_color-mix(in_oklab,var(--color-text)_7%,transparent),0_26px_60px_color-mix(in_oklab,var(--color-night-0)_70%,transparent)]"
      />
      <div
        ref={surface}
        style={art.tint ? ({ '--tint': art.tint } as CSSProperties) : undefined}
        className="tint-surface relative overflow-hidden rounded-panel"
      >
        {/* Backdrop and title are one target: interest in the image means "show me more". */}
        <button
          type="button"
          tabIndex={-1}
          data-details
          onClick={openDetails}
          className="block w-full cursor-pointer text-left"
        >
          {peek ? (
            <PeekBody peek={peek} title={card.title} poster={geo.poster} />
          ) : (
            <>
              <span
                ref={media}
                style={{ height: geo.media }}
                className="preview-media block overflow-hidden"
              >
                {backdrop && <img src={backdrop} alt="" decoding="async" />}
              </span>
              <span
                data-stagger
                className="block px-4 pt-2.5"
                style={{ minHeight: geo.poster.h * 0.42, paddingLeft: geo.poster.w + 30 }}
              >
                <span
                  className={cn(
                    'type-display line-clamp-2 block text-xl leading-tight font-bold text-text',
                    TITLE_HOVER,
                  )}
                >
                  {card.title}
                </span>
                {card.artist && (
                  <span className="mt-0.5 block text-sm text-text-2">{card.artist}</span>
                )}
                <TitleFacts card={{ ...card, artist: null }} genres={false} className="mt-1.5" />
              </span>
              {card.genres.length > 0 && (
                <span data-stagger className="mt-1 block px-4 text-sm text-text-2">
                  {card.genres.join(', ')}
                </span>
              )}
            </>
          )}
        </button>
        <div data-stagger className={cn('px-4 pb-4', peek ? 'pt-0.5' : 'pt-1')}>
          <PreviewActions
            card={card}
            requestable={requestable}
            onOpen={openDetails}
            details={t('discover.card.details')}
          />
        </div>
      </div>
      {/* The poster sits outside the clipped surface (it flies), so it joins the same target
          by its own click; like everything in the card it is no tab stop. */}
      <div
        ref={poster}
        data-details
        data-preview-poster
        onClick={openDetails}
        style={{
          top: geo.poster.top,
          width: geo.poster.w,
          height: geo.poster.h,
          borderRadius: geo.radius,
        }}
        className={cn(
          'absolute left-4 z-10 origin-top-left cursor-pointer overflow-hidden shadow-[0_10px_26px_color-mix(in_oklab,var(--color-night-0)_55%,transparent),0_0_0_1px_color-mix(in_oklab,var(--color-text)_10%,transparent)]',
          // Opened by keyboard: the focus ring travels with the cover (WCAG 2.4.11).
          keyboard && 'ring-2 ring-polaris ring-offset-2 ring-offset-night-1',
        )}
      >
        {art.src ? (
          // The lane's own picture (already loaded), so nothing empty flies.
          <img src={art.src} alt="" className="size-full bg-night-2 object-cover" />
        ) : (
          <Cover
            file={card.poster}
            title={card.title}
            kind={card.kind}
            sizes={`${geo.poster.w}px`}
            className="size-full rounded-none"
          />
        )}
      </div>
    </div>,
    document.body,
  )
}

/**
 * The card's action row: an available title opens in its media server (the context's one gold
 * action) under a state line; otherwise Request or the state chip, with a bar while it
 * downloads. Then the round Details button.
 */
function PreviewActions({
  card,
  requestable,
  onOpen,
  details,
}: {
  card: TitleCard
  requestable: boolean
  onOpen: () => void
  details: string
}) {
  const { t } = useTranslation('member')
  const state = cardState(card)
  const ready = state?.key === 'available' || state?.key === 'partlyAvailable'
  const openIn = useOpenIn(card, ready)
  const [target] = useOpenTargets(openIn.links)
  return (
    <>
      {ready && state && <StateLine state={state} service={target?.server} />}
      <div className="mt-3 flex items-center gap-2">
        {ready ? (
          target ? (
            <Button asChild variant="primary" size="sm">
              <OpenInAnchor to={target} tabIndex={-1}>
                <PlayIcon aria-hidden className="fill-current" />
                {t('title.openIn', { service: target.name })}
              </OpenInAnchor>
            </Button>
          ) : (
            openIn.pending && <Skeleton className="h-8 w-36 rounded-full" />
          )
        ) : (
          <QuickRequest card={card} requestable={requestable} onOpen={onOpen} size="sm" inert />
        )}
        <button
          type="button"
          tabIndex={-1}
          aria-label={details}
          onClick={onOpen}
          className="ml-auto grid size-9 shrink-0 cursor-pointer place-items-center rounded-full border border-text/25 text-text transition-colors duration-(--dur-1) hover:border-text/60"
        >
          <ChevronDownIcon aria-hidden className="size-4" />
        </button>
      </div>
      {target?.app && (
        <div className="mt-2.5 flex flex-wrap gap-x-4 gap-y-1">
          <InBrowser targets={[target]} tabIndex={-1} />
        </div>
      )}
      {state?.key === 'downloading' && state.percent != null && (
        <ProgressBar value={state.percent} className="mt-2.5 w-full [&>span:first-child]:flex-1" />
      )}
    </>
  )
}

/** A state's icon colour (the same tones as its chip). */
const TONE_TEXT: Record<StateTone, string> = {
  ok: 'text-ok',
  info: 'text-info',
  warn: 'text-warn',
  bad: 'text-bad',
  neutral: 'text-text-3',
}

/** "Available in Jellyfin": the state's icon in its tone, its label, the server once known. */
function StateLine({ state, service }: { state: StateView; service?: string }) {
  const { t } = useTranslation('member')
  const { icon: Icon, tone } = STATES[state.key]
  const label = stateLabel(state)
  return (
    <p className="mt-2.5 flex items-center gap-1.5 text-sm text-text">
      <Icon aria-hidden className={cn('size-4 shrink-0', TONE_TEXT[tone])} strokeWidth={2} />
      {service ? t('discover.card.stateIn', { state: label, service }) : label}
    </p>
  )
}

/** The title's underline while the pointer is on the card's details target. */
const TITLE_HOVER =
  'decoration-text/40 underline-offset-4 group-has-[[data-details]:hover]/card:underline'

/** Small uppercase labels: the kicker, the list's title and the sheet's left column. */
const LABEL = 'type-label text-[11px] leading-4 text-text-3'

/**
 * The Info-first body: a slot the flying poster lands in, beside it kicker, title and
 * subtitle; then the description (at most three lines) or the short list, then the facts.
 */
function PeekBody({
  peek,
  title,
  poster,
}: {
  peek: Peek
  title: string
  poster: { w: number; h: number }
}) {
  return (
    <>
      <span className="flex gap-3.5 p-4 pb-3">
        <span aria-hidden className="shrink-0" style={{ width: poster.w, height: poster.h }} />
        <span data-stagger className="flex min-w-0 flex-1 flex-col justify-center">
          <span className={cn(LABEL, 'block truncate')}>{peek.kicker.join(' · ')}</span>
          <span
            className={cn(
              'type-display mt-1 line-clamp-2 block text-xl leading-tight font-bold text-text',
              TITLE_HOVER,
            )}
          >
            {title}
          </span>
          {peek.subtitle && (
            <span className="mt-0.5 line-clamp-2 block text-sm text-text-2">{peek.subtitle}</span>
          )}
        </span>
      </span>
      {peek.description ? (
        <span data-stagger className="line-clamp-3 block px-4 text-sm text-text-2">
          {peek.description}
        </span>
      ) : (
        peek.rows.length > 0 && (
          <span data-stagger className="block px-4">
            {peek.rowsTitle && <span className={cn(LABEL, 'mb-1 block')}>{peek.rowsTitle}</span>}
            {peek.rows.map((row, i) => (
              <span
                // Same-named albums of one year or two discs' track 1 can repeat lead and text.
                key={i}
                className="flex items-baseline gap-3 py-0.5 text-sm"
              >
                <span className="type-data w-9 shrink-0 text-xs text-text-3">{row.lead}</span>
                <span className="min-w-0 flex-1 truncate text-text">{row.text}</span>
                {row.trail && (
                  <span className="type-data max-w-[40%] shrink-0 truncate text-xs text-text-3">
                    {row.trail}
                  </span>
                )}
              </span>
            ))}
            {peek.more && (
              <span className="mt-0.5 block pl-12 text-xs text-text-3">{peek.more}</span>
            )}
          </span>
        )
      )}
      {peek.facts.length > 0 && (
        <span data-stagger className="block px-4 pt-3">
          {peek.sheet ? <FactSheet facts={peek.facts} /> : <FactChips facts={peek.facts} />}
        </span>
      )}
    </>
  )
}

/** Three facts or more: a ruled sheet, the label left in small caps, the value right. */
function FactSheet({ facts }: { facts: PeekFact[] }) {
  return (
    <span data-fact-sheet className="grid grid-cols-[auto_1fr] text-sm">
      {facts.map((f) => (
        <span
          key={f.key}
          className="col-span-2 grid grid-cols-subgrid items-baseline border-t border-line py-1.5"
        >
          <span className={cn(LABEL, 'pr-5')}>{f.label}</span>
          <span className={cn('truncate text-text', f.data && 'type-data')}>{f.value}</span>
        </span>
      ))}
    </span>
  )
}

/** Fewer facts: quiet chips that read on their own ("240 episodes"). */
function FactChips({ facts }: { facts: PeekFact[] }) {
  return (
    <span data-fact-chips className="flex flex-wrap gap-1.5">
      {facts.map((f) => (
        <span
          key={f.key}
          title={f.label}
          className="inline-flex max-w-full items-center rounded-full bg-text/[0.07] px-2.5 py-1 text-xs text-text"
        >
          <span className={cn('truncate', f.data && f.chip === f.value && 'type-data')}>
            {f.chip}
          </span>
        </span>
      ))}
    </span>
  )
}
