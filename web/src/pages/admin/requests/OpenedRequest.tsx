import {
  BanIcon,
  CheckIcon,
  ChevronRightIcon,
  ExternalLinkIcon,
  EyeOffIcon,
  RotateCwIcon,
  XIcon,
} from 'lucide-react'
import { type ReactNode, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import { toast } from 'sonner'

import { useOnlyByHand } from '@/api/acquisitionServices'
import { useApiErrorMessage } from '@/api/errors'
import {
  type AdminRequest,
  type AdminRequestDetail,
  type AdminRequestItem,
  refOf,
  seasonLabel,
  useAdminRequest,
  useApproveRequests,
  useRetryAcquisition,
  useWishlist,
} from '@/api/requests'
import { ActionButton } from '@/components/ActionButton'
import { CategoryDot } from '@/components/CategoryDot'
import { PosterThumb } from '@/components/PosterThumb'
import { RequestStateChip } from '@/components/RequestStatus'
import { useMediaQuery } from '@/components/shell/useSidebar'
import { JourneyCard } from '@/components/StatusJourney'
import { Button } from '@/components/ui/button'
import { SheetDescription, SheetTitle } from '@/components/ui/sheet'
import { albumStory, reportOn, withoutSorterWords } from '@/lib/albumStory'
import { inboxLink } from '@/lib/attention'
import { formatAndList, formatDate, formatDateTime } from '@/lib/format'
import { albumTitles, onlyAlbum, useJourneyTitle } from '@/lib/journey'

import { requestLabel, useApprovalFeedback } from '../approvals'
import { AlbumDecisions } from '../decisions/AlbumDecisions'
import { RequestHistory } from '../decisions/RequestHistory'
import { AlbumReasons } from '../decisions/WhatHappened'
import { useTranslatedFailures } from '../failureText'
import { useCategoryLabel } from '../inbox/items'
import { Fact, Section } from './cells'
import { type Change, ChangeSomething } from './ChangeSomething'
import { Fold } from './Fold'
import { StateLead } from './StateLead'
import { type Deciding, deciding, isOpen, pending, stillWanted, unitsOfOpened } from './titles'
import { UnitNow } from './UnitNow'

/** Wide enough for the steps of a journey side by side. */
const MD = '(min-width: 48rem)'

interface Handlers {
  /** Another request, or an album of one (by its release group). */
  onOpen: (id: number, album?: string) => void
  onRevoke: (request: Deciding) => void
  onDecline: (request: Deciding) => void
}

/**
 * One requested title: its state in a sentence, what was decided, what is asked and can be answered
 * here, and closed below it what can be changed and everything else there is to know. A request for
 * several albums first lists them; each opens as its own title (`album`).
 */
export function OpenedRequest({
  id,
  album,
  ...on
}: Handlers & {
  id: number
  album: string | null
}) {
  const { t } = useTranslation(['admin', 'common'])
  const detail = useAdminRequest(id)
  if (!detail.data) {
    return (
      <div className="p-6">
        <SheetTitle className="type-display text-xl font-bold">
          {t('requests.detail.title', { id })}
        </SheetTitle>
        <SheetDescription className="mt-2 text-text-3">
          {detail.isError ? t('requests.loadFailed') : t('common:status.loading')}
        </SheetDescription>
      </div>
    )
  }
  return <Opened detail={detail.data} album={album} {...on} />
}

function Opened({
  detail,
  album,
  onOpen,
  onRevoke,
  onDecline,
}: Handlers & { detail: AdminRequestDetail; album: string | null }) {
  const { t } = useTranslation(['admin', 'common'])
  const translated = useTranslatedFailures()
  const whole = detail.request
  const { redacted } = whole
  const albums = whole.items.filter((i) => i.album)
  // One that was asked for alone needs no choice; a link may also name one that is not in it.
  const one =
    albums.length === 1 ? albums[0] : albums.find((i) => album !== null && i.album?.id === album)
  const isList = albums.length > 1 && !one
  const about = (r: AdminRequest): AdminRequest =>
    one ? { ...r, items: r.items.filter((i) => i.album?.id === one.album?.id) } : r
  const request = about(whole)
  const onWishlist = request.items.some((i) => i.journey.wishlist)
  const listed = useWishlist({ enabled: onWishlist }).data
  const noServices = useOnlyByHand(onWishlist)

  const others = (detail.others ?? []).filter((r) => about(r).items.length > 0)
  // One that has ended is its member's story; what others still wait for is on their requests.
  const ended = !request.items.some(isOpen)
  // Of a list of albums, each has others of its own: they are on its page.
  const live =
    ended || isList ? [whole] : [whole, ...others.filter((r) => about(r).items.some(isOpen))]
  const members = [...new Set(live.map((r) => r.member.displayName))]
  // A series is one title whoever asked for which season.
  const units = one || live.length === 1 ? request.items : unitsOfOpened(request, live.slice(1))

  const waiting = redacted
    ? []
    : live.filter((r) => pending(about(r))).map((r) => deciding(r, about(r).items, 'pending'))

  const revokes: Change[] = live
    .filter((r) => r.canRevoke && !ended)
    .map((r) => {
      const revoked = deciding(r, about(r).items, 'revoke')
      const { wanted, names } = stillWanted(revoked, [whole, ...(detail.others ?? [])])
      const { besides } = revoked
      // Albums are what the page is about; which seasons are whose it must say.
      const seasons = revoked.items.some((i) => i.season != null) && revoked.units
      return {
        key: `revoke-${r.id}`,
        icon: BanIcon,
        name: redacted
          ? t('requests.change.revoke.private')
          : [t('requests.change.revoke.name', { name: r.member.displayName }), seasons]
              .filter(Boolean)
              .join(': '),
        then: [
          redacted || wanted === 'some'
            ? t('requests.change.revoke.some')
            : wanted === 'all'
              ? t('requests.change.revoke.others', {
                  count: names.length,
                  names: formatAndList(names),
                })
              : t('requests.change.revoke.last'),
          besides.length > 0 &&
            t('needsYou.besides', { count: besides.length, albums: formatAndList(besides) }),
        ]
          .filter(Boolean)
          .join(' '),
        onClick: () => onRevoke(revoked),
      }
    })

  const needs = (
    <>
      {waiting.length > 0 && (
        <Approvals waiting={waiting} isAlbum={one != null} onDecline={onDecline} />
      )}
      {redacted && pending(whole) && (
        <Button asChild className="self-start">
          <Link to={inboxLink(`approval:${whole.id}`)}>{t('inbox.private.show')}</Link>
        </Button>
      )}
    </>
  )

  // One gold button: people who wait come first.
  const main = waiting.length > 0 ? 'secondary' : 'primary'
  const byItself = units.length === 1 ? units[0] : undefined
  const decidedAt = one?.acquisitionId
  const story =
    one?.journey.wishlist && decidedAt != null ? albumStory(detail, decidedAt) : undefined
  const said = decidedAt != null ? reportOn(detail, decidedAt) : undefined
  const shown = translated(withoutSorterWords(units))

  return (
    <div className="flex flex-col gap-6 p-6 pr-12">
      <header className="flex items-start gap-4">
        <PosterThumb
          file={one?.album?.cover ?? whole.poster}
          title={one?.album?.title ?? whole.title}
          category={whole.category}
        />
        <div className="flex min-w-0 flex-col gap-1">
          <SheetTitle className="type-display text-xl font-bold break-words">
            {one?.album?.title ?? whole.title}
          </SheetTitle>
          <SheetDescription asChild>
            <div className="flex flex-col gap-0.5 text-sm text-text-2">
              <span>
                {[
                  one && whole.title,
                  one ? one.album?.year : whole.year,
                  !one && !isList && seasonLabel(units.map((i) => i.season)),
                ]
                  .filter(Boolean)
                  .join(' · ')}
              </span>
              <span>{t('requests.opened.for', { names: formatAndList(members) })}</span>
            </div>
          </SheetDescription>
          {one && albums.length > 1 && (
            <button
              type="button"
              onClick={() => onOpen(whole.id)}
              className="relative cursor-pointer self-start rounded-control text-left text-sm font-semibold text-text-2 underline decoration-text-3 underline-offset-4 transition-colors after:absolute after:inset-x-0 after:-inset-y-3 hover:text-text"
            >
              {t('requests.opened.allAlbums', { count: albums.length })}
            </button>
          )}
        </div>
      </header>

      {story && one?.album && decidedAt != null ? (
        <AlbumDecisions
          acquisitionId={decidedAt}
          album={one.album}
          item={shown[0] ?? one}
          listed={listed?.find((a) => a.id === decidedAt)}
          report={said?.report}
          question={said?.question}
          story={story}
          changes={revokes}
          main={main}
        >
          <ItemNeeds item={one} request={request} main={main} />
          {needs}
        </AlbumDecisions>
      ) : (
        <>
          <div className="flex flex-col gap-4">
            {byItself && (redacted || byItself.decision !== 'pending_approval') && (
              <>
                <UnitNow item={shown[0] ?? byItself} listen={whole.kind === 'podcast'} />
                <ItemNeeds item={byItself} request={request} main={main} />
              </>
            )}
            {!byItself && (
              <Units
                items={shown}
                request={request}
                onAlbum={isList ? (next) => onOpen(whole.id, next) : undefined}
              />
            )}
            {needs}
          </div>
          <ChangeSomething changes={revokes} />
        </>
      )}

      <Fold label={t('requests.opened.history')}>
        <Everything
          detail={detail}
          request={request}
          items={translated(withoutSorterWords(request.items))}
          noServices={noServices}
          others={isList ? [] : others}
          onOpen={(next) => onOpen(next, one?.album?.id)}
        >
          {story && <AlbumReasons story={story} report={said?.report} />}
        </Everything>
      </Fold>
    </div>
  )
}

/** Who waits for the admin's approval, each with a yes or no; together with one press. */
function Approvals({
  waiting,
  isAlbum,
  onDecline,
}: {
  waiting: Deciding[]
  /** The page is about one album: which one waits need not be said. */
  isAlbum: boolean
  onDecline: (request: Deciding) => void
}) {
  const { t } = useTranslation(['admin', 'common'])
  const errorMessage = useApiErrorMessage()
  const feedback = useApprovalFeedback()
  const approve = useApproveRequests()
  const [error, setError] = useState<string | null>(null)
  const [sent, setSent] = useState<number | 'all'>()
  const several = waiting.length > 1
  const run = (requests: Deciding[], by: number | 'all') => {
    setError(null)
    setSent(by)
    approve.mutate(requests.map(refOf), {
      onSuccess: (result) => feedback(requests, result),
      onError: (e) => setError(errorMessage(e)),
    })
  }
  // One member can wait for several seasons with a request each.
  const who = ({ member, units }: Deciding) =>
    [member.displayName, !isAlbum && units].filter(Boolean).join(', ')
  const button = (request: Deciding) => (
    <div className="flex flex-wrap items-center gap-2">
      <ActionButton
        variant={several ? 'secondary' : 'primary'}
        size={several ? 'sm' : undefined}
        aria-label={several ? t('requests.opened.approve', { name: who(request) }) : undefined}
        busy={approve.isPending && sent === request.id}
        blocked={approve.isPending}
        onClick={() => run([request], request.id)}
        icon={<CheckIcon aria-hidden />}
      >
        {t('inbox.approve')}
      </ActionButton>
      <Button
        variant="ghost"
        size={several ? 'sm' : undefined}
        aria-label={several ? t('requests.opened.decline', { name: who(request) }) : undefined}
        onClick={() => onDecline(request)}
      >
        <XIcon aria-hidden />
        {t('inbox.decline')}
      </Button>
    </div>
  )
  return (
    <div className="flex flex-col items-start gap-4">
      <ul className="flex w-full flex-col gap-4">
        {waiting.map((request) => {
          const over = request.items.find(
            (i) => i.decision === 'pending_approval' && i.overQuota,
          )?.overQuota
          return (
            <li key={request.id} className="flex flex-col gap-3">
              <StateLead state={{ key: 'awaitingApproval' }}>
                <p>
                  {request.units && !isAlbum
                    ? t('requests.opened.waitsFor', {
                        name: request.member.displayName,
                        units: request.units,
                      })
                    : t('requests.opened.waits', { name: request.member.displayName })}
                </p>
                {over && (
                  <p className="text-sm text-warn">
                    {t('common:overQuota', {
                      used: over.used,
                      limit: over.limit,
                      count: over.days,
                    })}
                  </p>
                )}
                {request.besides.length > 0 && (
                  <p className="text-sm text-text-2">
                    {t('needsYou.besides', {
                      count: request.besides.length,
                      albums: formatAndList(request.besides),
                    })}
                  </p>
                )}
              </StateLead>
              {button(request)}
            </li>
          )
        })}
      </ul>
      {several && (
        <ActionButton
          variant="primary"
          busy={approve.isPending && sent === 'all'}
          blocked={approve.isPending}
          onClick={() => run(waiting, 'all')}
          icon={<CheckIcon aria-hidden />}
        >
          {t('requests.opened.approveAll', { count: waiting.length })}
        </ActionButton>
      )}
      {error && <RowError message={error} />}
    </div>
  )
}

function RowError({ message }: { message: string }) {
  const { t } = useTranslation('admin')
  return (
    <p role="alert" className="text-sm text-bad">
      {t('inbox.rowError', { message })}
    </p>
  )
}

/** What one thing needs beside an approval: another try, the writes back on, a look at the source. */
function ItemNeeds({
  item,
  request,
  main = 'secondary',
  small = false,
}: {
  item: AdminRequestItem
  request: AdminRequest
  main?: 'primary' | 'secondary'
  /** One of several. */
  small?: boolean
}) {
  const { t } = useTranslation('admin')
  const errorMessage = useApiErrorMessage()
  const retry = useRetryAcquisition()
  const [error, setError] = useState<string | null>(null)
  const { acquisitionId } = item
  const unit = item.album?.title ?? seasonLabel([item.season])
  if (item.state === 'failed' && acquisitionId != null) {
    return (
      <div className="flex flex-col items-start gap-2">
        <ActionButton
          variant={main}
          size={small ? 'sm' : undefined}
          aria-label={small && unit ? `${t('requests.detail.submitAgain')}: ${unit}` : undefined}
          busy={retry.isPending}
          onClick={() => {
            setError(null)
            retry.mutate(acquisitionId, {
              onSuccess: () =>
                toast(
                  request.category === 'adult'
                    ? t('inbox.failed.submittedPrivate')
                    : t('inbox.failed.submitted', {
                        title: requestLabel({ ...request, items: [item] }),
                      }),
                ),
              onError: (e) => setError(errorMessage(e)),
            })
          }}
          icon={<RotateCwIcon aria-hidden />}
        >
          {t('requests.detail.submitAgain')}
        </ActionButton>
        {error && <RowError message={error} />}
      </div>
    )
  }
  if (item.journey.steps.some((s) => s.step === 'held')) {
    return <Way to="/admin/inbox">{t('requests.detail.heldOpen')}</Way>
  }
  if (item.sourceMessage && item.state === 'in_progress' && acquisitionId != null) {
    return (
      <Way to={`/admin/downloads?open=${acquisitionId}`}>{t('requests.detail.openDownload')}</Way>
    )
  }
  return null
}

function Way({ to, children }: { to: string; children: ReactNode }) {
  return (
    <Button asChild size="sm" className="self-start">
      <Link to={to}>{children}</Link>
    </Button>
  )
}

/** Several seasons, or several albums, each with its own sentence; an album opens as a title. */
function Units({
  items,
  request,
  onAlbum,
}: {
  items: AdminRequestItem[]
  request: AdminRequest
  onAlbum?: (album: string) => void
}) {
  const { t } = useTranslation('admin')
  return (
    <ul className="flex flex-col divide-y divide-line rounded-card border border-line">
      {items.map((item) => {
        const { album, season } = item
        const name = album?.title ?? (season != null && t('requests.detail.season', { n: season }))
        return (
          <li key={item.id} className="flex flex-col gap-2 px-4 py-3">
            {album && onAlbum ? (
              <button
                type="button"
                onClick={() => onAlbum(album.id)}
                className="group flex min-h-8 cursor-pointer items-center justify-between gap-3 rounded-control text-left font-semibold text-text max-lg:min-h-11"
              >
                <span className="min-w-0 break-words group-hover:underline">{name}</span>
                <ChevronRightIcon aria-hidden className="size-4 shrink-0 text-text-3" />
              </button>
            ) : (
              name && <p className="font-semibold text-text">{name}</p>
            )}
            <UnitNow item={item} />
            {!onAlbum && <ItemNeeds item={item} request={request} small />}
          </li>
        )
      })}
    </ul>
  )
}

/** History and details: what happened, why, and the facts nobody needs every day. */
function Everything({
  detail: { events, ...detail },
  request,
  items,
  noServices,
  others,
  onOpen,
  children,
}: {
  detail: AdminRequestDetail
  request: AdminRequest
  /** Of `request`, as they are shown. */
  items: AdminRequestItem[]
  noServices: boolean
  others: AdminRequest[]
  onOpen: (id: number) => void
  /** Why the sorter did what it did. */
  children: ReactNode
}) {
  const { t } = useTranslation(['admin', 'common'])
  const journeyTitle = useJourneyTitle()
  const categoryLabel = useCategoryLabel()
  const phone = !useMediaQuery(MD)
  const albums = items.flatMap(({ album, acquisitionId, journey }) =>
    journey.wishlist && album && acquisitionId != null ? [{ album, id: acquisitionId }] : [],
  )
  const stories = albums.map(({ id }) => albumStory({ events, ...detail }, id))
  // Whose step it was is only a question where there are several.
  const titles =
    items.length > 1 ? new Map(albums.map(({ id, album }) => [id, album.title])) : undefined
  const steps = Math.max(0, ...items.map((i) => i.journey.steps.length))
  const downloads = items.filter((i) => i.acquisitionId != null && !i.journey.wishlist)
  const single = onlyAlbum(items)
  return (
    <div className="flex flex-col gap-6">
      <Section title={t('requests.detail.history')}>
        <RequestHistory
          events={events}
          stories={stories}
          titles={titles}
          // What only the admin brings was never searched for.
          byHand={noServices && items.every((i) => i.journey.wishlist)}
        />
      </Section>
      {children}
      {!request.redacted && (
        <Section title={t('requests.detail.journey')}>
          <div className="rounded-card border border-line p-4 [--beads-ground:var(--color-night-1)]">
            <JourneyCard
              title={journeyTitle(request.title, request.kind, null, single?.title)}
              units={items}
              albums={albumTitles(items)}
              listen={request.kind === 'podcast'}
              // Five names side by side do not fit a phone.
              layout={phone && steps > 4 ? 'column' : 'row'}
              explain={false}
              admin
            />
          </div>
        </Section>
      )}
      <Section title={t('requests.opened.facts')}>
        <dl className="grid grid-cols-[max-content_1fr] gap-x-6 gap-y-2 text-sm">
          <Fact label={t('requests.detail.member')}>
            {request.redacted ? (
              request.member.displayName
            ) : (
              <Link to={`/admin/people/members/${request.member.id}`} className="hover:underline">
                {request.member.displayName}{' '}
                <span className="text-text-3">{request.member.username}</span>
              </Link>
            )}
          </Fact>
          <Fact label={t('requests.detail.category')}>
            <span className="inline-flex items-center gap-2">
              <CategoryDot category={request.category} />
              {categoryLabel(request.category)}
            </span>
          </Fact>
          <Fact label={t('requests.detail.requested')}>{formatDateTime(request.createdAt)}</Fact>
          <Fact label={t('requests.detail.updated')}>{formatDateTime(request.updatedAt)}</Fact>
          {request.kind === 'series' && (
            <Fact label={t('requests.detail.follow')}>
              {request.follow ? t('requests.detail.followYes') : t('requests.detail.followNo')}
            </Fact>
          )}
        </dl>
        {request.hidden && (
          <p className="flex items-center gap-2 text-sm text-text-3">
            <EyeOffIcon aria-hidden className="size-3.5" strokeWidth={1.75} />
            {t('requests.detail.hiddenByMember')}
          </p>
        )}
        <div className="flex flex-wrap items-center gap-2 empty:hidden">
          {downloads.map((item) => (
            <Button key={item.id} asChild size="sm" variant="ghost" className="-ml-3">
              <Link to={`/admin/downloads?open=${item.acquisitionId}`}>
                {t('requests.detail.openDownload')}
                {downloads.length > 1 &&
                  `: ${item.album?.title ?? seasonLabel([item.season]) ?? ''}`}
              </Link>
            </Button>
          ))}
          {single && (
            <Button asChild size="sm" variant="ghost" className="-ml-3">
              <a
                href={`https://musicbrainz.org/release-group/${single.id}`}
                target="_blank"
                rel="noreferrer"
                aria-label={t('albums.musicbrainzLabel', { title: single.title })}
              >
                {t('albums.musicbrainz')}
                <ExternalLinkIcon aria-hidden />
              </a>
            </Button>
          )}
        </div>
      </Section>
      {others.length > 0 && (
        <Section title={t('requests.opened.others')}>
          <ul className="flex flex-col divide-y divide-line rounded-card border border-line">
            {others.map((other) => (
              <li key={other.id}>
                <button
                  type="button"
                  onClick={() => onOpen(other.id)}
                  className="flex min-h-11 w-full cursor-pointer flex-wrap items-center justify-between gap-x-3 gap-y-1 rounded-card px-4 py-2 text-left text-sm transition-colors hover:bg-night-1"
                >
                  <span>
                    <span className="font-semibold text-text">{other.member.displayName}</span>{' '}
                    <span className="text-text-3">{formatDate(other.createdAt)}</span>
                  </span>
                  <RequestStateChip
                    units={
                      single ? other.items.filter((i) => i.album?.id === single.id) : other.items
                    }
                    state={other.state}
                    stage={other.stage}
                    arrivingIn={other.arrivingIn}
                    admin
                  />
                </button>
              </li>
            ))}
          </ul>
        </Section>
      )}
    </div>
  )
}
