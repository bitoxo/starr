import { CheckIcon, ExternalLinkIcon, PlusIcon } from 'lucide-react'
import { Dialog as DialogPrimitive, Tabs as TabsPrimitive } from 'radix-ui'
import {
  type ReactNode,
  type Ref,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  useImperativeHandle,
  type RefObject,
} from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'

import { type CategoryName, coverImage } from '@/api/categories'
import {
  type TitleRef,
  useDiscoverCategories,
  useMyRequests,
  useWithdrawRequest,
} from '@/api/discover'
import { ActionButton } from '@/components/ActionButton'
import { Marker } from '@/components/Marker'
import { OpenInAnchor, OpenInMore, useOpenTargets } from '@/components/OpenIn'
import type { UnitJourney } from '@/components/StatusJourney'
import { useApiErrorMessage } from '@/api/errors'
import {
  followCutoff,
  followOf,
  isPending,
  useFollow,
  useFollows,
  useUnfollow,
} from '@/api/follows'
import type { components } from '@/api/schema'
import { CategoryDot } from '@/components/CategoryDot'
import { IconSwap } from '@/components/IconSwap'
import { FadeImage, FramedImage } from '@/components/FadeImage'
import { StateChip } from '@/components/StateChip'
import { JourneyCard } from '@/components/StatusJourney'
import { DESKTOP } from '@/components/shell/useSidebar'
import { Button } from '@/components/ui/button'
import { HeldContent } from '@/components/ui/held-content'
import { Switch } from '@/components/ui/switch'
import { withdrawables } from '@/lib/detail'
import { RESULT_IN } from '@/lib/result'
import { scrollBehavior, useGlide, useMoving } from '@/lib/motion'
import { matchesMedia } from '@/lib/media'
import { focusElement } from '@/lib/returnFocus'
import { formatDay, formatNumber } from '@/lib/format'
import { followBrings } from '@/lib/follows'
import { serviceName } from '@/lib/services'
import { type StateView, unitsState } from '@/lib/states'
import { toastsAbove } from '@/lib/toastsAbove'
import { cn } from '@/lib/utils'

/*
 * Building blocks the four detail views share (A7): the header, the tabs, the request card with its
 * inline journey, the follow controls, fact lists and the selection bar.
 */

type OpenInLink = components['schemas']['OpenInLink']
type Attribution = components['schemas']['Attribution']

/** Category line above the title: dot, category, and anything that belongs to it (networks). */
export function CategoryLine({ category, extra }: { category: CategoryName; extra?: string }) {
  const { t } = useTranslation('member')
  return (
    <p className="flex items-center gap-2 text-sm text-text-2">
      <CategoryDot category={category} />
      <span>
        {t(`categories.${category}`)}
        {extra && <span className="text-text-3"> · {extra}</span>}
      </span>
    </p>
  )
}

/**
 * The header: an optional backdrop (movie, series) fading into the surface with its image
 * scrim, the cover overlapping its lower edge, and the text blocks beside it, which rise one
 * after the other on entrance (A2: 40 ms stagger, none with reduced motion).
 */
export function DetailHeader({
  backdrop,
  cover,
  square = false,
  bar,
  player,
  children,
}: {
  /** Proxied backdrop URL and its `srcSet`, or null for music (no backdrops). */
  backdrop: { src: string; srcSet: string } | null
  cover: ReactNode
  square?: boolean
  /** Pills in line with the dialog's close button, left of it. */
  bar?: ReactNode
  /** A player over the backdrop; null keeps its place while it is closed, absent there is none. */
  player?: ReactNode
  children: ReactNode
}) {
  const hasPlayer = player !== undefined
  const image = backdrop && (
    <FadeImage
      src={backdrop.src}
      srcSet={backdrop.srcSet}
      sizes="(min-width: 1024px) 1120px, 100vw"
      alt=""
      decoding="async"
      className="absolute inset-0 size-full object-cover"
    />
  )
  const pills = bar && (
    <div className="absolute top-3 right-safe-18 z-20 flex gap-2 lg:top-4 lg:right-23">{bar}</div>
  )
  const content = (
    <div
      className={cn(
        'relative grid items-end gap-4 px-gutter sm:gap-6',
        square
          ? 'grid-cols-[7rem_minmax(0,1fr)] sm:grid-cols-[11rem_minmax(0,1fr)]'
          : 'grid-cols-[6rem_minmax(0,1fr)] sm:grid-cols-[9.5rem_minmax(0,1fr)]',
        backdrop && !hasPlayer && '-mt-20 sm:-mt-28',
      )}
    >
      {/* Beside a player's place the text sits below it; the cover still reaches up. */}
      <div className={cn('detail-settle', hasPlayer && 'lg:-mt-25')}>{cover}</div>
      <div className="detail-stagger flex min-w-0 flex-col gap-2 pb-1">{children}</div>
    </div>
  )
  if (!hasPlayer) {
    return (
      <header className="relative">
        {backdrop ? (
          <div className="detail-backdrop relative aspect-[21/8] min-h-56 w-full overflow-hidden lg:rounded-t-panel">
            {image}
          </div>
        ) : (
          <div className="h-16 sm:h-20" />
        )}
        {pills}
        {content}
      </header>
    )
  }
  // One stage, laid out the same whether it plays or not: wide layouts keep the player's place
  // free, so nothing below moves when it opens or closes.
  return (
    <header className="@container relative grid grid-cols-[minmax(0,1fr)]">
      {/* As high as `aspect-[21/8] min-h-56`, which Safari makes too wide in an absolute box. */}
      <div className="detail-backdrop absolute top-0 left-0 w-full h-[max(14rem,100cqw*8/21)] overflow-hidden lg:rounded-t-panel">
        {image}
      </div>
      {pills}
      {/* Wide layouts: at least as high as a header without a player. */}
      <div aria-hidden className="[grid-area:1/1] max-lg:hidden">
        <div className="aspect-[21/8] min-h-56 w-full" />
        <div className="h-29" />
      </div>
      <div className="relative flex min-w-0 flex-col justify-between [grid-area:1/1]">
        <div
          data-player-place={player ? 'open' : 'closed'}
          className={cn(
            // Narrow layouts: the player needs more height than the backdrop, so its place opens
            // and closes smoothly and takes what is below along. The player is as high as the screen
            // allows (a phone on its side), but at least the 200 px YouTube asks for.
            '[--player:max(12.5rem,min((100cqw-var(--safe-left)-var(--safe-right))*9/16,var(--safe-height)-5.5rem))]',
            'flex justify-end pt-17 max-lg:items-start max-lg:overflow-hidden max-lg:pr-(--safe-right) max-lg:pl-(--safe-left) lg:pt-18 lg:pr-10 lg:pb-4',
            'motion-safe:max-lg:transition-[height] motion-safe:max-lg:duration-(--dur-4) motion-safe:max-lg:ease-in-out',
            player
              ? 'max-lg:h-[calc(var(--player)+5.5rem)]'
              : 'max-lg:h-[calc(max(14rem,100cqw*8/21)-5rem)] sm:max-lg:h-[calc(max(14rem,100cqw*8/21)-7rem)]',
          )}
        >
          <div className="w-full shrink-0 max-lg:h-(--player) lg:aspect-video lg:w-1/2">
            {player}
          </div>
        </div>
        <div className="mt-auto">{content}</div>
      </div>
    </header>
  )
}

/**
 * The title itself, as the dialog's accessible name. A `note` (the disambiguation that tells two
 * artists or albums of one name apart) sits beside it, short and muted, never as body text; the
 * Details tab has it in full.
 */
export function DetailTitle({ children, note }: { children: ReactNode; note?: string | null }) {
  const title = (
    <DialogPrimitive.Title className="type-display text-2xl leading-tight font-extrabold break-words text-text sm:text-3xl lg:text-4xl">
      {children}
    </DialogPrimitive.Title>
  )
  if (!note) return title
  return (
    <div className="flex min-w-0 flex-wrap items-baseline gap-x-3 gap-y-1">
      {title}
      <span title={note} className="max-w-full truncate text-sm text-text-3 sm:max-w-80">
        {note}
      </span>
    </div>
  )
}

/** Header facts in one row, numbers in tabular figures. One longer than a line wraps. */
export function Facts({ children }: { children: ReactNode }) {
  return (
    <p className="flex flex-wrap items-center gap-x-4 gap-y-1.5 text-sm text-text-2 [&>*]:max-w-full [&>*]:shrink-0">
      {children}
    </p>
  )
}

/** The certification as a small outlined badge ("Rated 12"). */
export function CertificationBadge({ rating }: { rating: string }) {
  const { t } = useTranslation('member')
  return (
    <span
      title={t('discover.card.certification', { rating })}
      className="type-data inline-flex h-5 items-center rounded-control border-[1.5px] border-current px-1.5 text-xs font-semibold text-text"
    >
      <span className="sr-only">{t('discover.card.certification', { rating })}</span>
      <span aria-hidden>{rating}</span>
    </span>
  )
}

/** The view's body: the tabs, and beside them (above them on narrow screens) the aside. */
export function DetailBody({ aside, children }: { aside: ReactNode; children: ReactNode }) {
  return (
    <div className="grid gap-8 px-gutter pt-6 pb-[max(--spacing(12),var(--safe-bottom)+--spacing(4))] lg:grid-cols-[minmax(0,1fr)_20rem] lg:gap-10 lg:pt-8">
      <div className="min-w-0 max-lg:order-2">{children}</div>
      <aside className="flex min-w-0 flex-col gap-3 max-lg:order-1">{aside}</aside>
    </div>
  )
}

export type DetailTab = { value: string; label: string; content: ReactNode; keepMounted?: boolean }

/**
 * The tabs (`role="tablist"`, arrow keys through Radix). The first tab takes focus once the
 * view is there, unless the user already moved focus inside the dialog (A7).
 */
export function DetailTabs({
  tabs,
  value,
  onValueChange,
}: {
  tabs: DetailTab[]
  value: string
  onValueChange: (value: string) => void
}) {
  const { t } = useTranslation('member')
  const list = useRef<HTMLDivElement>(null)
  useEffect(() => {
    const dialog = list.current?.closest('[role="dialog"]')
    const active = document.activeElement
    // On the dialog itself, or lost with the view it was in (a discography tile): the first tab.
    if (dialog && (active === dialog || active === document.body || !dialog.contains(active))) {
      const tab = list.current?.querySelector<HTMLElement>('[role="tab"][data-state="active"]')
      // On phones without scrolling to it: the tabs may be below the fold.
      if (tab) focusElement(tab, { quiet: !matchesMedia(DESKTOP) })
    }
  }, [])
  return (
    <TabsPrimitive.Root value={value} onValueChange={onValueChange}>
      <TabsPrimitive.List
        ref={list}
        aria-label={t('detail.tabsLabel')}
        // Scrolls sideways on narrow screens, never up and down: `overflow-x: auto` alone makes
        // overflow-y `auto` too. The divider is an inset shadow inside the list's 44 px, so the
        // tabs fit it exactly and their underline covers it.
        data-marker-row
        className="isolate -mx-1 flex gap-1 overflow-x-auto overflow-y-hidden px-1 shadow-[inset_0_-1px_0_var(--color-line)] [scrollbar-width:none] max-lg:pr-14"
      >
        {tabs.map((tab) => (
          <TabsPrimitive.Trigger
            key={tab.value}
            value={tab.value}
            className={cn(
              'relative h-11 shrink-0 cursor-pointer rounded-t-control px-3.5 text-base whitespace-nowrap text-text-2 transition-colors duration-(--dur-1) hover:text-text',
              'focus-visible:-outline-offset-2 data-[state=active]:text-text',
            )}
          >
            {tab.value === value && <Marker line className="inset-x-2.5" />}
            {tab.label}
          </TabsPrimitive.Trigger>
        ))}
      </TabsPrimitive.List>
      {tabs.map((tab) => (
        <TabsPrimitive.Content
          key={tab.value}
          value={tab.value}
          forceMount={tab.keepMounted ? true : undefined}
          className="pt-6 outline-none focus-visible:outline-2 focus-visible:outline-offset-4 data-[state=inactive]:hidden"
        >
          {tab.content}
        </TabsPrimitive.Content>
      ))}
    </TabsPrimitive.Root>
  )
}

/** A section heading inside a tab. */
export function SectionHeading({ id, children }: { id?: string; children: ReactNode }) {
  return (
    <h3 id={id} className="type-display text-xl font-bold text-text">
      {children}
    </h3>
  )
}

/** Label/value rows (the Details tab). Rows without a value are left out. */
export function FactList({ rows }: { rows: [string, ReactNode][] }) {
  const shown = rows.filter(([, value]) => value != null && value !== '' && value !== false)
  return (
    <dl className="grid grid-cols-1 gap-x-6 gap-y-1 text-base sm:grid-cols-[minmax(9rem,auto)_1fr] sm:gap-y-3">
      {shown.map(([label, value]) => (
        <div key={label} className="contents">
          <dt className="text-sm text-text-3 max-sm:mt-3 sm:text-base">{label}</dt>
          <dd className="min-w-0 break-words text-text">{value}</dd>
        </div>
      ))}
    </dl>
  )
}

/** The credit a data source asks for (JustWatch for providers, MusicBrainz for genres). */
export function Credit({
  attributions,
  data,
  children,
}: {
  attributions: Attribution[]
  data: Attribution['data']
  /** The credit's wording; defaults to "Data from <source>". */
  children?: (credit: Attribution) => ReactNode
}) {
  const { t } = useTranslation('member')
  const credit = attributions.find((a) => a.data === data)
  if (!credit) return null
  return (
    <p className="text-sm text-text-3">
      <a
        href={credit.url}
        target="_blank"
        rel="noopener noreferrer"
        className="rounded-control underline underline-offset-4 hover:text-text-2"
      >
        {children ? children(credit) : t('detail.credit', { source: credit.source })}
      </a>
    </p>
  )
}

/** A round monogram for people without a picture (cast, artists; A6). */
export function Monogram({
  name,
  square = false,
  className,
}: {
  name: string
  /** A rounded square (labels) instead of the round shape of people. */
  square?: boolean
  className?: string
}) {
  const initials = name
    .split(/\s+/)
    .filter(Boolean)
    .slice(0, 2)
    .map((part) => part[0]?.toUpperCase() ?? '')
    .join('')
  return (
    <span
      aria-hidden
      className={cn(
        'type-display grid aspect-square place-items-center border border-line bg-night-2 font-bold text-text-2',
        square ? 'rounded-card' : 'rounded-full',
        className,
      )}
    >
      {initials}
    </span>
  )
}

/**
 * An artist's picture in the round shape of people (A6), the monogram when there is none or it
 * does not load. Which picture an artist has is the server's one rule.
 */
export function ArtistPicture({
  name,
  picture,
  sizes,
  className,
}: {
  name: string
  /** The image reference (`cover`), or null. */
  picture: string | null | undefined
  sizes: string
  className?: string
}) {
  // Remembered per picture: another artist's picture is tried again.
  const [failed, setFailed] = useState<string | null>(null)
  if (!picture || failed === picture) {
    return <Monogram name={name} className={cn('w-full', className)} />
  }
  return (
    <FramedImage
      src={coverImage(picture, '500')}
      srcSet={`${coverImage(picture, '250')} 250w, ${coverImage(picture, '500')} 500w`}
      sizes={sizes}
      alt=""
      decoding="async"
      onError={() => setFailed(picture)}
      className="aspect-square w-full rounded-full shadow-[0_12px_28px_rgb(0_0_0/0.45)] ring-1 ring-text/10"
    />
  )
}

/**
 * The request card (A7): where the title stands, as one chip or, for the member's own requests, by
 * the journey inline (never both for the same state), a sentence, the one Polaris action
 * (Request, Open in …), "Withdraw request" while allowed and the follow switch.
 * `cardRef` is where focus goes when the action it was on gives way. The scene page shares it with
 * its own `withdraw`.
 */
export function RequestCard({
  target,
  withdraw,
  headingLevel: Heading = 'h3',
  state,
  note,
  journeyTitle,
  journeys,
  albums,
  action,
  quota,
  openIn = [],
  openInPrimary = false,
  outcome,
  cardRef,
  heading,
  summary,
  children,
}: {
  /** The title whose waiting requests the card offers to withdraw (member requests). */
  target?: TitleRef
  /** Replaces the member withdraw action (the scene page withdraws its private request). */
  withdraw?: ReactNode
  /** The card's (hidden) heading level: h3 inside the overlay, h2 on the scene page. */
  headingLevel?: 'h2' | 'h3'
  state: StateView | null
  note?: string | null
  journeyTitle: string
  journeys: UnitJourney[]
  albums?: Record<string, string>
  /** The request action, if one applies now. */
  action?: ReactNode
  /** The member's quota for that action (`QuotaNote`), shown right under it. */
  quota?: ReactNode
  openIn?: OpenInLink[]
  /** "Open in" is the card's (and the view's) one gold action. */
  openInPrimary?: boolean
  /** What the last request did, announced politely. */
  outcome?: ReactNode
  cardRef: Ref<HTMLElement>
  /** The card's hidden heading; "Request and status" by default. */
  heading?: string
  /** In place of the journeys' timeline: a short line where they live elsewhere (an artist). */
  summary?: ReactNode
  children?: ReactNode
}) {
  const { t } = useTranslation('member')
  const headingId = useId()
  const targets = useOpenTargets(openIn)
  // The journeys below say where it is: a chip only for what they don't say.
  const chip =
    journeys.length > 0 && !summary && unitsState(journeys)?.key === state?.key ? null : state
  // Requested while the card is open: the status comes in where the button was.
  const [wasRequested] = useState(journeys.length > 0)
  const arrived = journeys.length > 0 && !wasRequested
  // What a press changes in the card moves what is below it along.
  const card = useRef<HTMLElement>(null)
  useImperativeHandle(cardRef, () => card.current as HTMLElement)
  useGlide(card, [journeys.length, Boolean(action), Boolean(outcome)].join())
  return (
    <section
      ref={card}
      tabIndex={-1}
      aria-labelledby={headingId}
      // Status and follow switch drop their divider when nothing sits above them (only the heading
      // and the empty live region do).
      className="flex flex-col gap-4 rounded-panel border border-line bg-night-0/60 p-5 outline-none [&>:empty:nth-child(2)+.border-t]:border-t-0 [&>:empty:nth-child(2)+.border-t]:pt-0"
    >
      <Heading id={headingId} className="sr-only">
        {heading ?? t('detail.requestCard')}
      </Heading>
      {(chip || note) && (
        <div className="flex flex-col items-start gap-2">
          {chip && <StateChip state={chip} className={arrived ? RESULT_IN : undefined} />}
          {note && <p className="text-sm text-text-2">{note}</p>}
        </div>
      )}
      {(action || openIn.length > 0) && (
        <div className="flex flex-col gap-2">
          {action}
          {action && quota}
          {targets.map((target, i) => (
            <Button
              key={target.url}
              asChild
              variant={openInPrimary && i === 0 ? 'primary' : 'secondary'}
              className="w-full"
            >
              <OpenInAnchor
                to={target}
                title={target.app ? undefined : t('title.openInHint', { name: target.name })}
              >
                <ExternalLinkIcon aria-hidden />
                {t('title.openIn', {
                  service: target.app ? target.name : serviceName(target.service),
                })}
              </OpenInAnchor>
            </Button>
          ))}
          <OpenInMore links={openIn} targets={targets} className="mt-1 justify-center" />
        </div>
      )}
      <div aria-live="polite" className="empty:hidden">
        {outcome}
      </div>
      {journeys.length > 0 && summary && <div className="border-t border-line pt-4">{summary}</div>}
      {journeys.length > 0 && !summary && (
        <div className={cn('border-t border-line pt-4', arrived && 'animate-in fade-in-0')}>
          <JourneyCard
            title={journeyTitle}
            units={journeys}
            albums={albums}
            layout="column"
            heading={false}
          />
        </div>
      )}
      {journeys.length > 0 && (withdraw ?? (target && <Withdraw target={target} card={card} />))}
      {children}
    </section>
  )
}

/** "Withdraw request" for each of the member's requests still waiting for approval. */
function Withdraw({ target, card }: { target: TitleRef; card: RefObject<HTMLElement | null> }) {
  const { t } = useTranslation('member')
  const mine = useMyRequests()
  const withdraw = useWithdrawRequest()
  const errorMessage = useApiErrorMessage()
  const list = withdrawables(mine.data ?? [], target)
  // The requests are read again after a new one, so its button comes a moment after the status.
  useGlide(card, list.length)
  if (list.length === 0) return null
  const label = (w: (typeof list)[number]) =>
    // From an album's page, a request of several albums names them all: it takes back each.
    list.length === 1 && !(target.kind === 'album' && w.albums.length > 1)
      ? t('detail.withdraw')
      : w.seasons.length > 0
        ? t('detail.withdrawSeasons', {
            count: w.seasons.length,
            seasons: w.seasons.map((n) => formatNumber(n)).join(', '),
          })
        : t('detail.withdrawAlbums', { albums: w.albums.join(', ') })
  return (
    <div className="-mx-1 flex flex-col items-start gap-1">
      {list.map((w) => (
        <ActionButton
          key={w.id}
          size="sm"
          variant="ghost"
          busy={withdraw.isPending && withdraw.variables === w.id}
          blocked={withdraw.isPending}
          doing="withdrawing"
          onClick={(event) => {
            const hadFocus = event.currentTarget === document.activeElement
            // The card itself, found now: after the refetch this button may be gone.
            const section = event.currentTarget.closest('section')
            // Not per-call callbacks: they never fire once the refetch unmounts this list.
            withdraw
              .mutateAsync(w.id)
              .then(() => {
                toast(t('requests.withdrawn'))
                // The button goes; focus stays in the card, never on <body>.
                if (hadFocus && section?.isConnected) focusElement(section, { quiet: true })
              })
              .catch((error: unknown) => toast.error(errorMessage(error)))
          }}
        >
          {label(w)}
        </ActionButton>
      ))}
    </div>
  )
}

/**
 * Following an artist, as in a streaming app: one tap and the button says "Following" at once
 * (the server stores the follow and reads the artist later), the same button unfollows, and only a
 * failure speaks up. What following brings ("New albums and EPs", from the admin's release types)
 * stands beside it, short, and is the button's description. `compact`, on an artist's card, is the
 * button alone, named after the artist; what following brings stands once at the row
 * (`describedBy`).
 */
export function FollowButton({
  titleRef,
  name,
  compact = false,
  describedBy,
  tabIndex,
}: {
  titleRef: TitleRef
  name: string
  compact?: boolean
  describedBy?: string
  tabIndex?: number
}) {
  const { t } = useTranslation('member')
  const follows = useFollows()
  const follow = useFollow()
  const unfollow = useUnfollow()
  const errorMessage = useApiErrorMessage()
  const categories = useDiscoverCategories()
  const id = useId()
  const current = followOf(follows.data, titleRef)
  const types = categories.data?.find((c) => c.category === 'music')?.releaseTypes
  // Before following: a new follow also asks for the last 30 days (one from before keeps its date).
  const brings = types ? followBrings(types, t, !current) : null
  const onError = (error: unknown) => toast.error(errorMessage(error))
  // A tap while the last one is still on its way waits for it: a follow shown before the server
  // answered has no id to end yet.
  const busy = follow.isPending || unfollow.isPending || (current && isPending(current))
  const toggle = () => {
    if (current) unfollow.mutate(current.id, { onError })
    else follow.mutate({ ref: titleRef, name }, { onError })
  }
  const following = current !== undefined
  const label = following ? t('follows.following') : t('follows.follow')
  const button = (
    <ActionButton
      size="sm"
      className={cn(current && 'border-text-3')}
      aria-label={compact ? `${label}: ${name}` : undefined}
      aria-describedby={
        compact ? (current ? undefined : describedBy) : brings ? `${id}-brings` : undefined
      }
      busy={Boolean(busy)}
      doing="saving"
      disabled={follows.isPending}
      icon={<IconSwap swapped={following} from={<PlusIcon />} to={<CheckIcon />} />}
      tabIndex={tabIndex}
      onClick={toggle}
    >
      {/* Both words have their room, so nothing beside the button moves. */}
      <span className="grid">
        <FollowWord shown={!following}>{t('follows.follow')}</FollowWord>
        <FollowWord shown={following}>{t('follows.following')}</FollowWord>
      </span>
    </ActionButton>
  )
  if (compact) return button
  return (
    <div data-follow className="flex flex-wrap items-center gap-x-3 gap-y-1.5 pt-2">
      {button}
      {brings && (
        <span id={`${id}-brings`} className="text-sm text-text-3">
          {brings}
        </span>
      )}
    </div>
  )
}

function FollowWord({ shown, children }: { shown: boolean; children: ReactNode }) {
  return (
    <span
      aria-hidden={!shown || undefined}
      className={cn(
        'col-start-1 row-start-1 transition-opacity duration-(--dur-1)',
        !shown && 'opacity-0',
      )}
    >
      {children}
    </span>
  )
}

/**
 * The follow switch of a series (new seasons) or a label (new releases), with what it does.
 * `ended` softens it: hidden for an ended series nobody follows, a note when followed.
 */
export function FollowSwitch({
  titleRef,
  title,
  ended = false,
}: {
  titleRef: TitleRef
  title: string
  ended?: boolean
}) {
  const { t } = useTranslation('member')
  const follows = useFollows()
  const follow = useFollow()
  const unfollow = useUnfollow()
  const errorMessage = useApiErrorMessage()
  const id = useId()
  const current = followOf(follows.data, titleRef)
  const context = titleRef.kind === 'label' ? titleRef.kind : undefined
  if (ended && !current) return null
  const onError = (error: unknown) => toast.error(errorMessage(error))
  const hint = () => {
    if (ended) return t('detail.seriesEnded')
    if (!current) return t('follows.followHint', { context })
    if (current.knownThrough != null) {
      return t('follows.followingHint', {
        context: 'label',
        date: formatDay(current.knownThrough),
        count: current.weeklyCap ?? undefined,
      })
    }
    const cutoff = followCutoff(current)
    return cutoff === null
      ? t('follows.followingHintAll')
      : t('follows.followingHint', { season: cutoff })
  }
  return (
    <div data-follow className="flex items-start justify-between gap-4 border-t border-line pt-4">
      <div className="flex min-w-0 flex-col gap-0.5">
        <label htmlFor={id} className="cursor-pointer text-base font-medium text-text">
          {t('follows.followTitle', { context })}
        </label>
        <p id={`${id}-hint`} className="text-sm text-text-3">
          {hint()}
        </p>
      </div>
      {/* A 44 px target around the small switch (touch). */}
      <span className="-m-3 grid size-11 shrink-0 place-items-center">
        <Switch
          id={id}
          aria-describedby={`${id}-hint`}
          checked={current !== undefined}
          busy={follow.isPending || unfollow.isPending}
          disabled={follows.isPending}
          onCheckedChange={(on) =>
            on
              ? follow.mutate(
                  { ref: titleRef, name: context ? title : undefined },
                  {
                    onSuccess: () => toast(t('follows.followed', { title })),
                    onError,
                  },
                )
              : current &&
                unfollow.mutate(current.id, {
                  onSuccess: () => toast(t('follows.unfollowed', { title })),
                  onError,
                })
          }
        />
      </span>
    </div>
  )
}

/**
 * The bar under a selectable list (seasons, albums): a hint until something is chosen, then a card
 * with the gold request action, sticking to the bottom of the view; "Everything is available" when
 * nothing can be chosen. The card's place is kept free from the start (`.selection-bar`), so it
 * rises and goes without moving anything, and at the end of the list it covers no row. Without the
 * action nothing sticks or covers the tiles. The bar stays one element either way: focus parked on
 * it after a request survives the switch.
 */
export function SelectionBar({
  children,
  action,
  quota,
}: {
  children: ReactNode
  action?: ReactNode
  /** The member's quota for the request (`QuotaNote`), on its own line in the bar. */
  quota?: ReactNode
}) {
  const up = Boolean(action)
  const moving = useMoving(up)
  const raised = up || moving
  const bar = useRef<HTMLDivElement>(null)
  const wasRaised = useRef(raised)
  const [wasUsed, setWasUsed] = useState(up)
  if (up && !wasUsed) setWasUsed(true)
  // A long quota line needs more than the place kept free: then it opens smoothly.
  useGlide(bar, raised && children)
  useLayoutEffect(() => {
    const active = document.activeElement
    // The button goes while it has focus (its last album was taken meanwhile).
    if (!up && active !== bar.current && bar.current?.contains(active)) {
      focusElement(bar.current, { quiet: true })
    }
  }, [up])
  useLayoutEffect(() => (raised ? toastsAbove(bar.current) : undefined), [raised])
  // Focus parked here after a request: no longer stuck to the bottom, the bar is back behind the
  // list. Who works with the keyboard is taken there, so the focus ring is never out of sight.
  useLayoutEffect(() => {
    if (wasRaised.current && !raised && bar.current?.matches(':focus-visible')) {
      bar.current.scrollIntoView?.({ block: 'nearest', behavior: scrollBehavior() })
    }
    wasRaised.current = raised
  }, [raised])
  return (
    <div
      ref={bar}
      data-selection-bar
      tabIndex={-1}
      className={cn(
        'selection-bar -mx-1 mt-4 grid rounded-card',
        raised && 'sticky bottom-0 z-10 max-lg:bottom-safe-3',
      )}
    >
      {raised ? (
        <div
          // An element of its own, not the hint's: only a new one rises.
          key="card"
          className="selection-card flex min-w-0 flex-wrap items-center justify-between gap-3 rounded-card border border-line bg-night-2 py-3 pr-3 pl-4"
          data-open={up || undefined}
          data-moving={moving || undefined}
          inert={!up || undefined}
          aria-hidden={!up || undefined}
        >
          <HeldContent open={up}>
            <div className="min-w-0 text-sm text-text-2">{children}</div>
            {action}
            <SelectionQuota>{quota}</SelectionQuota>
          </HeldContent>
        </div>
      ) : (
        <div
          key="hint"
          className={cn(
            'flex min-w-0 flex-col gap-1 px-1 text-sm text-text-3',
            // Back after the card, not on opening the view.
            wasUsed &&
              'motion-safe:animate-[detail-fade-in_var(--dur-2)_var(--ease-out)_backwards]',
          )}
        >
          <div>{children}</div>
          <SelectionQuota>{quota}</SelectionQuota>
        </div>
      )}
    </div>
  )
}

/** Its own line, and none while the note renders nothing (no quota in the category). */
function SelectionQuota({ children }: { children: ReactNode }) {
  return (
    <div data-quota className="basis-full empty:hidden">
      {children}
    </div>
  )
}
