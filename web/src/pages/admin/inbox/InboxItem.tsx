import {
  CheckIcon,
  CircleCheckIcon,
  CircleIcon,
  EyeIcon,
  PlayIcon,
  RotateCwIcon,
  XIcon,
} from 'lucide-react'
import { type ReactNode, useEffect, useId, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import { toast } from 'sonner'

import { useAccountPlan, useConfirmAccountPlan, useDecideAccount } from '@/api/accounts'
import type { AttentionItem, PausedWrites } from '@/api/attention'
import { useApiErrorMessage } from '@/api/errors'
import { useSetPrivateUnlock } from '@/api/privacy'
import {
  type AdminRequest,
  REASON_MAX,
  refOf,
  unitsLabel,
  useApproveRequests,
  useRejectRequests,
  useRetryAcquisition,
} from '@/api/requests'
import { useServices, useSetWritesPaused } from '@/api/services'
import { useSortAgain } from '@/api/sorting'
import { UnderWay } from '@/components/Spinner'
import { ActionButton } from '@/components/ActionButton'
import { RequiredMark } from '@/components/FormField'
import { PosterThumb } from '@/components/PosterThumb'
import { ProgressFill } from '@/components/ProgressFill'
import { Button } from '@/components/ui/button'
import { OPEN_MUSIC } from '@/lib/attention'
import { ElevationCancelled, useElevation } from '@/lib/elevation'
import { formatDateTime, formatRelative } from '@/lib/format'
import { PRIVATE_TOAST_PREFIX } from '@/lib/privateGate'
import { overQuotaOf } from '@/lib/quota'
import { ARTIST_OFF, MUSIC_SERVER, OWN_SERVICES, SORTER, serviceErrorKey } from '@/lib/services'
import { cn } from '@/lib/utils'
import { heldLabel } from '@/lib/writes'

import { AdminDocsLink } from '../AdminDocsLink'
import { AlbumSuggestions } from '../AlbumSuggestions'
import { ConfirmPlanDialog } from '../AccountWrites'
import { requestLabel, useApprovalFeedback } from '../approvals'
import { useArtistOffText } from '../failureText'
import { ResumeWritesDialog, WritesControl } from '../WritesControl'
import { MemberLinkEffects } from '../AccountChanges'
import { Actions } from './Actions'
import { AlbumMatches } from './AlbumMatches'
import { AlbumActions, AlbumMatter } from './albums'
import { aboutSorter, albumName, KIND, requestLink, useCategoryLabel, useItemTitle } from './items'
import { LibraryActions } from './LibraryActions'
import { InboxEntry, useActionError } from './useActionError'

/*
 * One item of the admin attention model as a row of the Inbox: what it is about in plain words, who
 * and when, its actions, and what opens under its arrow. Rows are of equal rank, so none has a gold
 * action. Private items stay neutral until the admin shows them.
 */

const SETUP_LINK = {
  services: '/admin/media/services',
  categories: '/admin/media/categories',
  two_step: '/admin/system/security',
  members: '/admin/people/invitations',
} as const

const KNOWN_CODES = [
  'transient',
  'throttled',
  'credentials_invalid',
  'rejected',
  'not_found',
  'unknown',
] as const

function codeKey(code: string): (typeof KNOWN_CODES)[number] | 'other' {
  return KNOWN_CODES.find((known) => known === code) ?? 'other'
}

/** The small picture at the start of a row: the cover, a lock for a neutral row, or the kind. */
export function ItemThumb({ item }: { item: AttentionItem }) {
  const title = useItemTitle(item)
  const request = item.request
  const acquisition = item.acquisition
  const question = item.albumQuestion
  const category = request?.category ?? acquisition?.category ?? (question ? 'music' : undefined)
  const poster = request?.poster ?? acquisition?.poster ?? question?.cover
  if (request || acquisition || question) {
    return <PosterThumb file={poster} title={title} category={category} />
  }
  const { icon: Icon } = KIND[item.kind]
  return (
    <span
      aria-hidden
      className="grid size-11 shrink-0 place-items-center rounded-card border border-line bg-night-2 text-text-3"
    >
      <Icon className="size-4.5" strokeWidth={1.75} />
    </span>
  )
}

function Technical({ children }: { children: ReactNode }) {
  const { t } = useTranslation('admin')
  return (
    <div className="w-full">
      <p className="text-text-3">{t('inbox.technicalDetails')}</p>
      <pre className="type-data mt-1 max-h-48 overflow-auto rounded-control border border-line bg-night-0 p-3 text-xs whitespace-pre-wrap text-text-2">
        {children}
      </pre>
    </div>
  )
}

/** What a failed or stuck download says itself; nothing of a private one. */
const reasonOf = ({ kind, acquisition }: AttentionItem) =>
  !acquisition || acquisition.redacted
    ? null
    : (kind === 'failed'
        ? [acquisition.lastError, acquisition.errorCode].filter(Boolean).join('\n')
        : acquisition.sourceMessage) || null

const KEEPS_TRYING = ['transient', 'throttled']

/** Whether `ItemMore` has something to say. */
export const hasMore = (item: AttentionItem) => {
  const { kind, acquisition, service, accountFailure, category, album } = item
  switch (kind) {
    case 'failed':
      return reasonOf(item) !== null || acquisition?.serviceName == null
    case 'service_failing':
      return (service?.waiting ?? 0) > 0
    case 'category_closed':
      return category?.sourceName != null
    case 'account_failed':
      return Boolean(accountFailure?.detail)
    case 'album_unlisted':
      return album != null
    case 'stuck':
    case 'own_service_failed':
    case 'own_service_silent':
    case 'albums_not_recognised':
      return true
    default:
      return false
  }
}

/** The rest about something stuck: its row only says what is wrong and what to do. */
export function ItemMore({ item }: { item: AttentionItem }) {
  const { t } = useTranslation('admin')
  const sorter = aboutSorter(item)
  const { acquisition, service } = item
  const reason = reasonOf(item)
  switch (item.kind) {
    case 'failed':
    case 'stuck':
      return (
        <>
          {item.kind === 'failed' && acquisition && !acquisition.serviceName && (
            <p>{t('inbox.failed.noSource')}</p>
          )}
          {item.kind === 'stuck' && (
            <p>
              {t('inbox.stuck.next', {
                source: acquisition?.serviceName ?? t('acquisitions.sourceRemoved'),
              })}
            </p>
          )}
          {reason && <Technical>{reason}</Technical>}
        </>
      )
    case 'category_closed':
      return item.category?.sourceName ? <p>{t('inbox.closed.lost')}</p> : null
    case 'service_failing':
      return service && service.waiting > 0 ? (
        <p>
          {t('inbox.service.waiting', { count: service.waiting })}
          {/* Other errors are not tried again: the request comes back as failed. */}
          {KEEPS_TRYING.includes(service.error) && ` ${t('inbox.service.keepsTrying')}`}
        </p>
      ) : null
    case 'account_failed':
      return item.accountFailure?.detail ? (
        <Technical>{item.accountFailure.detail}</Technical>
      ) : null
    case 'album_unlisted':
      return <p className="max-w-prose">{t('needsYou.unlisted.hint')}</p>
    case 'own_service_failed':
      return (
        <>
          <Albums item={item} />
          {sorter && item.code === 'no_files' ? (
            <p>{t('inbox.ownFailed.done')}</p>
          ) : sorter ? (
            <p>{t('inbox.ownFailed.goes')}</p>
          ) : (
            item.count && <p>{t('inbox.ownFailed.text')}</p>
          )}
        </>
      )
    case 'own_service_silent':
      return <p>{t('inbox.ownSilent.unused', { context: sorter ? 'sorter' : undefined })}</p>
    case 'albums_not_recognised':
      return (
        <>
          <Albums item={item} />
          <p>{t('inbox.notRecognised.scanned')}</p>
        </>
      )
    default:
      return null
  }
}

/** What an item is about, below its title: a plain sentence and the next step. */
export function ItemBody({ item, looks }: { item: AttentionItem; looks: boolean }) {
  const { t } = useTranslation(['admin', 'common'])
  const category = useCategoryLabel()
  const sorter = aboutSorter(item)
  const { request, acquisition } = item
  const artistOff = useArtistOffText(acquisition?.errorCode === ARTIST_OFF)
  switch (item.kind) {
    case 'approval': {
      if (!request) return null
      if (request.redacted)
        return <p className="text-sm text-text-2">{t('inbox.private.hidden')}</p>
      const units = unitsLabel(request.items.filter((i) => i.decision === 'pending_approval'))
      // Why it waits when the member's quota held it, so the admin can decide.
      const over = overQuotaOf(request.items)
      return (
        <div className="text-sm text-text-2">
          <p>
            {[
              units,
              request.year != null ? String(request.year) : null,
              request.follow ? t('inbox.approval.follows') : null,
            ]
              .filter(Boolean)
              .join(' · ') || category(request.category)}
          </p>
          {over && (
            <p className="text-warn">
              {t('common:overQuota', { used: over.used, limit: over.limit, count: over.days })}
            </p>
          )}
        </div>
      )
    }
    case 'failed':
    case 'stuck': {
      if (!acquisition) return null
      const source = acquisition.serviceName ?? t('acquisitions.sourceRemoved')
      const context = acquisition.journey.wishlist ? 'wishlist' : undefined
      const failed = item.kind === 'failed'
      let text = t('inbox.stuck.sentence', { source })
      if (failed) {
        if (!acquisition.serviceName) {
          text = `${t('inbox.failed.sentenceRemoved')} ${t('inbox.failed.nextRemoved')}`
        } else if (acquisition.errorCode === ARTIST_OFF) {
          text = artistOff(source)
        } else {
          text = `${t('inbox.failed.sentence', { source, context })} ${reasonOf(item) ? t('inbox.failed.next', { context }) : t('inbox.failed.nextHidden')}`
        }
      }
      return <p className="text-sm text-text-2">{text}</p>
    }
    case 'category_closed': {
      const c = item.category
      if (!c) return null
      const name = category(c.category)
      return (
        <p className="text-sm text-text-2">
          {c.sourceName
            ? t(
                c.category === 'podcasts'
                  ? 'inbox.closed.incompletePodcasts'
                  : c.category === 'music'
                    ? 'inbox.closed.incompleteMusic'
                    : 'inbox.closed.incomplete',
                { source: c.sourceName },
              )
            : t('inbox.closed.noSource', { category: name })}
        </p>
      )
    }
    case 'service_failing':
      return (
        <p className="text-sm text-text-2">
          {item.service
            ? t(serviceErrorKey(item.service.error), {
                defaultValue: t('services.errors.unknown'),
              })
            : t('inbox.service.hidden')}
        </p>
      )
    case 'checks_overdue':
      return <p className="text-sm text-text-2">{t('inbox.overdue.text')}</p>
    case 'account_conflict': {
      const c = item.conflict
      if (!c) return null
      return (
        <p className="text-sm text-text-2">
          {c.kind === 'nameTaken'
            ? t('inbox.conflict.nameTaken', { service: c.serviceName })
            : c.kind === 'missing' && c.since
              ? t('needsYou.accounts.conflict.missingSince', { when: formatRelative(c.since) })
              : t(`needsYou.accounts.conflict.${c.kind}`)}
        </p>
      )
    }
    case 'account_failed': {
      const f = item.accountFailure
      return (
        f && <p className="text-sm text-text-2">{t(`needsYou.accounts.code.${codeKey(f.code)}`)}</p>
      )
    }
    case 'account_deviation': {
      const d = item.deviation
      if (!d) return null
      return (
        <p className="text-sm text-text-2">
          {d.actions.map((a) => t(`accounts.step.${a}`, { username: '' })).join(' · ')}.{' '}
          {t('inbox.deviation.hint')}
        </p>
      )
    }
    case 'account_without_password':
      return <p className="text-sm text-text-2">{t('needsYou.accounts.withoutPasswordHint')}</p>
    case 'library_unmapped': {
      const l = item.library
      if (!l) return null
      return (
        <p className="text-sm text-text-2">
          {t('inbox.library.where', {
            server: l.serviceName,
            content: t(`categories.libraries.content.${l.content}`),
          })}
        </p>
      )
    }
    case 'library_stale':
      return <p className="text-sm text-text-2">{t('inbox.stale.hint')}</p>
    case 'album_unlisted': {
      const a = item.album
      if (!a) return null
      return (
        <p className="text-sm text-text-2">
          {t('needsYou.unlisted.where', {
            source: a.source ?? '—',
            libraries: a.libraries ?? '—',
          })}
        </p>
      )
    }
    case 'album_suggested':
      return (
        <p className="text-sm text-text-2">
          {t('inbox.missing.text', { count: item.albumNote?.members.length ?? 1 })}
        </p>
      )
    case 'album_question':
      return item.albumQuestion ? <AlbumMatter question={item.albumQuestion} looks={looks} /> : null
    case 'albums_matched':
      return <p className="text-sm text-text-2">{t('inbox.matches.text')}</p>
    case 'albums_not_found':
      return <p className="text-sm text-text-2">{t('inbox.notFound.text')}</p>
    case 'own_service_failed': {
      // The sorter's own words on this are English, and Starr has better ones.
      const noFiles = sorter && item.code === 'no_files'
      return (
        <p className="text-sm break-words text-text-2">
          {noFiles
            ? t('inbox.ownFailed.noFiles')
            : [
                item.message && t('inbox.ownFailed.says', { message: item.message }),
                sorter && t('inbox.ownFailed.sorter'),
              ]
                .filter(Boolean)
                .join(' ')}
        </p>
      )
    }
    case 'own_service_silent':
      return (
        <p className="text-sm text-text-2">
          {t('inbox.ownSilent.waiting', { count: item.count ?? 0 })}{' '}
          {t('inbox.ownSilent.text', { context: sorter ? 'sorter' : undefined })}
        </p>
      )
    case 'own_service_paused':
      return (
        <p className="text-sm text-text-2">
          {t('inbox.ownSilent.waiting', { count: item.count ?? 0 })} {t('inbox.ownPaused.text')}
        </p>
      )
    case 'albums_not_recognised':
      return <p className="text-sm text-text-2">{t('inbox.notRecognised.text')}</p>
    case 'held':
    case 'writes_paused':
      return item.writes ? <WritesBody writes={item.writes} /> : null
    case 'account_plan_held': {
      const p = item.plan
      if (!p) return null
      return (
        <p className="text-sm text-text-2">
          {p.reason === 'overCap'
            ? p.recent > 0
              ? t('needsYou.accounts.held.overCapRecent', {
                  count: p.destructive,
                  cap: p.cap,
                  recent: p.recent,
                })
              : t('needsYou.accounts.held.overCap', { count: p.destructive, cap: p.cap })
            : t('needsYou.accounts.held.noRecentRun')}
        </p>
      )
    }
    case 'setup': {
      const steps = item.setup ?? []
      const done = steps.filter((s) => s.done).length
      const next = steps.findIndex((s) => !s.done)
      return (
        <div className="text-sm text-text-2">
          <p>{t('inbox.setup.done', { done, total: steps.length })}</p>
          <div aria-hidden className="mt-2 h-1 max-w-72 overflow-hidden rounded-full bg-line">
            <ProgressFill value={steps.length ? done / steps.length : 0} className="bg-ok" />
          </div>
          <ul className="mt-3 grid gap-1.5">
            {steps.map((s, i) => (
              <li
                key={s.step}
                className={cn(
                  'flex items-center gap-2.5',
                  s.done && 'text-text-3 line-through decoration-line',
                  i === next && 'text-text',
                )}
              >
                {s.done ? (
                  <CircleCheckIcon aria-hidden className="size-4 text-ok" />
                ) : (
                  <CircleIcon aria-hidden className="size-4" />
                )}
                <span>
                  {t(`inbox.setup.step.${s.step}`)}
                  <span className="sr-only">
                    {' '}
                    · {s.done ? t('inbox.setup.stepDone') : t('inbox.setup.stepOpen')}
                  </span>
                </span>
              </li>
            ))}
          </ul>
          <AdminDocsLink topic="quickStart" className="mt-2" />
        </div>
      )
    }
  }
}

/** Which albums an item stands for: the first few, each with the way to its request. */
function Albums({ item: { albums, count = 0 } }: { item: AttentionItem }) {
  const { t } = useTranslation('admin')
  if (!albums?.length) return null
  const more = (count ?? 0) - albums.length
  return (
    <ul aria-label={t('inbox.albums.label')} className="flex flex-col items-start">
      {albums.map((album) => (
        <li key={album.acquisitionId} className="break-words text-text">
          {album.requestId == null ? (
            albumName(album)
          ) : (
            <Link
              to={requestLink(album.requestId)}
              className="inline-block underline decoration-text-3 underline-offset-4 transition-colors hover:decoration-text max-lg:py-3"
            >
              {albumName(album)}
            </Link>
          )}
        </li>
      ))}
      {more > 0 && <li>{t('inbox.albums.more', { count: more })}</li>}
    </ul>
  )
}

function WritesBody({ writes }: { writes: PausedWrites }) {
  const { t } = useTranslation('admin')
  const held = writes.held
  // The same writes state as on every admin page; the row brings its own action.
  const services = useServices()
  const service = services.data?.find((s) => s.id === writes.serviceId)
  // The Inbox polls; when the item changes (more held, paused by Starr), so did the service.
  const changed = `${writes.pausedAt}:${writes.automatic}:${held?.total}:${held?.stopTotal}:${writes.playlists}`
  const { refetch } = services
  useEffect(() => {
    void refetch()
  }, [changed, refetch])
  const more = held ? held.total - held.preview.length : 0
  return (
    <div className="flex flex-col gap-1.5 text-sm text-text-2">
      {service && <WritesControl service={service} action={false} waitingLink={false} />}
      <p>
        {writes.kind === 'source'
          ? held && held.total > 0
            ? t('inbox.writes.heldIntro', { count: held.total })
            : held && held.stopTotal > 0
              ? t('inbox.writes.stopsIntro', { count: held.stopTotal })
              : t('inbox.writes.nothingHeld')
          : t(`inbox.writes.${writes.kind}Wait`)}
      </p>
      {held && held.total > 0 && (
        <ul className="grid gap-1 text-text">
          {held.preview.map((h, i) => (
            <li key={i} className="flex items-center gap-2 truncate">
              <span aria-hidden className="size-1.5 shrink-0 rounded-full bg-text-3" />
              {heldLabel(h)}
            </li>
          ))}
          {more > 0 && <li className="text-text-3">{t('inbox.writes.more', { count: more })}</li>}
        </ul>
      )}
      {held && held.total > 0 && held.stopTotal > 0 && (
        <p>{t('inbox.writes.stopsIntro', { count: held.stopTotal })}</p>
      )}
      {writes.kind === 'accounts' &&
        (writes.canResume ? (
          <p className="flex items-center gap-1.5 text-text">
            <CircleCheckIcon aria-hidden className="size-4 text-ok" />
            {t('inbox.writes.cleared')}
          </p>
        ) : (
          <p>{t('inbox.writes.waitsFor', { names: writes.adminsWithoutTotp.join(', ') })}</p>
        ))}
    </div>
  )
}

/** Who asked (approvals), and since when. */
export function ItemWho({ item }: { item: AttentionItem }) {
  const member = item.request?.member
  return (
    <div className="text-sm leading-snug text-text-2">
      {member && <span className="text-text">{member.displayName}</span>}
      {item.since && (
        <time
          dateTime={item.since}
          title={formatDateTime(item.since)}
          className="type-data block text-xs text-text-3"
        >
          {formatRelative(item.since)}
        </time>
      )}
    </div>
  )
}

type Done = (id: string) => void

/**
 * The actions of one item. Inline steps (a decline reason, "Show to decide", a conflict's choice)
 * open inside the item. `onResolved` runs once the item is done.
 */
export function ItemActions(props: ItemActionsProps) {
  const { item, onResolved } = props
  return (
    <InboxEntry value={{ id: item.id, onGone: () => onResolved(item.id) }}>
      <ActionsOf {...props} />
    </InboxEntry>
  )
}

interface ItemActionsProps {
  item: AttentionItem
  /** Some service would look for an album again. */
  looks: boolean
  open: boolean
  onToggle: () => void
  onResolved: Done
}

function ActionsOf({ item, looks, open, onToggle, onResolved }: ItemActionsProps) {
  const sorter = aboutSorter(item)
  switch (item.kind) {
    case 'approval':
      return item.request ? (
        <ApprovalActions item={item} request={item.request} onResolved={onResolved} />
      ) : null
    case 'failed':
      return <RetryAction item={item} onResolved={onResolved} />
    case 'stuck':
      return (
        <Actions>
          <LinkButton
            to={`/admin/downloads?open=${item.acquisition?.id ?? ''}`}
            label="inbox.stuck.openDownload"
          />
        </Actions>
      )
    case 'category_closed':
      return (
        <Actions>
          <ClosedLink item={item} />
        </Actions>
      )
    case 'service_failing':
    case 'checks_overdue':
      return (
        <Actions>
          <LinkButton to="/admin/media/services" label="inbox.service.open" />
        </Actions>
      )
    case 'account_conflict':
      return hasChoice(item) ? (
        <OpenChoice item={item} open={open} onToggle={onToggle} />
      ) : (
        <Actions>
          <LinkButton
            to={`/admin/people/members/${item.conflict?.memberId ?? ''}`}
            label="inbox.conflict.openMember"
          />
        </Actions>
      )
    case 'account_failed':
    case 'account_deviation':
    case 'account_without_password': {
      const memberId =
        item.accountFailure?.memberId ?? item.deviation?.memberId ?? item.withoutPassword?.memberId
      return (
        <Actions>
          <LinkButton
            to={`/admin/people/members/${memberId ?? ''}`}
            label="inbox.conflict.openMember"
          />
        </Actions>
      )
    }
    case 'library_unmapped':
      return item.library ? (
        <LibraryActions library={item.library} onResolved={() => onResolved(item.id)} />
      ) : null
    case 'library_stale':
      return (
        <Actions>
          <LinkButton
            to={
              item.staleLibrary?.category === 'music'
                ? MUSIC_SERVER.pathname + MUSIC_SERVER.search + MUSIC_SERVER.hash
                : `/admin/media/categories/${item.staleLibrary?.category ?? ''}`
            }
            label="inbox.stale.remap"
          />
        </Actions>
      )
    case 'album_unlisted':
      return null
    case 'album_suggested':
      return item.albumNote ? (
        <AlbumSuggestions note={item.albumNote} onSettled={() => onResolved(item.id)} />
      ) : null
    case 'albums_matched':
      return (
        <AlbumMatches matches={item.albumMatches ?? []} onSettled={() => onResolved(item.id)} />
      )
    case 'album_question':
      return item.albumQuestion ? (
        <AlbumActions
          question={item.albumQuestion}
          looks={looks}
          onResolved={() => onResolved(item.id)}
        />
      ) : null
    case 'albums_not_found':
      return (
        <Actions>
          <LinkButton to="/admin/downloads?show=not_found" label="inbox.notFound.open" />
        </Actions>
      )
    case 'albums_not_recognised': {
      const [only, another] = item.albums ?? []
      return (
        <Actions>
          {only?.requestId != null && !another ? (
            <LinkButton to={requestLink(only.requestId)} label="inbox.albums.open" />
          ) : (
            <LinkButton to="/admin/requests?music=attention" label="inbox.albums.all" />
          )}
        </Actions>
      )
    }
    case 'own_service_failed':
      return sorter ? (
        <SorterAgain item={item} onResolved={onResolved} />
      ) : (
        <Actions>
          <ServiceLink sorter={false} />
        </Actions>
      )
    case 'own_service_silent':
    case 'own_service_paused':
      return (
        <Actions>
          <ServiceLink sorter={sorter} />
        </Actions>
      )
    case 'held':
    case 'writes_paused':
      return item.writes ? (
        <ResumeActions item={item} writes={item.writes} onResolved={onResolved} />
      ) : null
    case 'account_plan_held':
      return (
        <Actions>
          <LinkButton
            to={`/admin/media/accounts?service=${item.plan?.serviceId ?? ''}`}
            label="inbox.plan.review"
          />
        </Actions>
      )
    case 'setup': {
      const next = item.setup?.find((s) => !s.done)
      return next ? (
        <Actions>
          <SetupLink step={next.step} />
        </Actions>
      ) : null
    }
  }
}

function SetupLink({ step }: { step: keyof typeof SETUP_LINK }) {
  const { t } = useTranslation('admin')
  return (
    <Button asChild size="sm" variant="ghost">
      <Link
        to={SETUP_LINK[step]}
        aria-label={t('inbox.setup.nextLabel', { step: t(`inbox.setup.step.${step}`) })}
      >
        {t('inbox.setup.next')}
      </Link>
    </Button>
  )
}

function ClosedLink({ item }: { item: AttentionItem }) {
  const { t } = useTranslation('admin')
  const category = useCategoryLabel()
  const c = item.category
  if (!c) return null
  return (
    <Button asChild size="sm" variant="ghost">
      <Link to={`/admin/media/categories/${c.category}`}>
        {t('inbox.closed.open', { category: category(c.category) })}
      </Link>
    </Button>
  )
}

function LinkButton({
  to,
  label,
}: {
  to: string
  label:
    | 'inbox.stuck.openDownload'
    | 'inbox.conflict.openMember'
    | 'inbox.service.open'
    | 'inbox.stale.remap'
    | 'inbox.notFound.open'
    | 'inbox.albums.open'
    | 'inbox.albums.all'
    | 'inbox.ownSilent.open'
    | 'inbox.ownSilent.toSorter'
    | 'inbox.plan.review'
}) {
  const { t } = useTranslation('admin')
  return (
    <Button asChild size="sm" variant="ghost">
      <Link to={to}>{t(label)}</Link>
    </Button>
  )
}

/** The set-up is put right: the sorter goes on with all albums it stopped at. */
function SorterAgain({ item, onResolved }: { item: AttentionItem; onResolved: Done }) {
  const { t } = useTranslation('admin')
  const title = useItemTitle(item)
  const retry = useSortAgain()
  const { error, clear, fail } = useActionError()
  return (
    <>
      <Actions>
        <ActionButton
          size="sm"
          variant="ghost"
          busy={retry.isPending}
          onClick={() => {
            clear()
            retry.mutateAsync(undefined).then(
              ({ albums }) => {
                // What the sorter itself says is wrong stays until it has worked.
                if (item.code === 'no_files') onResolved(item.id)
                toast(t(albums > 0 ? 'inbox.retry.all' : 'inbox.retry.none', { count: albums }))
              },
              (e: unknown) => fail(e, title),
            )
          }}
          icon={<RotateCwIcon aria-hidden />}
        >
          {t('inbox.retry.action')}
        </ActionButton>
        <ServiceLink sorter />
      </Actions>
      <RowError error={error} />
    </>
  )
}

/** To where a service the admin runs is set up, or Starr's own sorter. */
function ServiceLink({ sorter }: { sorter: boolean }) {
  return sorter ? (
    <LinkButton to={SORTER.pathname + SORTER.hash} label="inbox.ownSilent.toSorter" />
  ) : (
    <LinkButton to={OWN_SERVICES.pathname + OWN_SERVICES.hash} label="inbox.ownSilent.open" />
  )
}

/** A failed row action says so at the row, other rows stay usable. */
function RowError({ error }: { error: string | null }) {
  const { t } = useTranslation('admin')
  if (!error) return null
  return (
    <p role="alert" className="basis-full text-sm text-bad">
      {t('inbox.rowError', { message: error })}
    </p>
  )
}

function ApprovalActions({
  item,
  request,
  onResolved,
}: {
  item: AttentionItem
  request: AdminRequest
  onResolved: Done
}) {
  const { t } = useTranslation('admin')
  const approve = useApproveRequests()
  const reject = useRejectRequests()
  const unlock = useSetPrivateUnlock()
  const feedback = useApprovalFeedback()
  const { error, clear, fail } = useActionError()
  const [step, setStep] = useState<'decline' | 'unlock' | null>(null)
  const [reason, setReason] = useState('')
  const [missing, setMissing] = useState(false)
  const reasonRef = useRef<HTMLInputElement>(null)
  const firstRef = useRef<HTMLButtonElement>(null)
  const approveRef = useRef<HTMLButtonElement>(null)
  const declineRef = useRef<HTMLButtonElement>(null)
  const showRef = useRef<HTMLButtonElement>(null)
  // Leaving a step re-renders the row's buttons: focus goes back to the one that opened it.
  const refocus = useRef(false)
  // After "Show to decide": focus Approve once the row names the title.
  const wantApprove = useRef(false)
  const reasonId = useId()
  const errorId = `${reasonId}-error`
  const label = request.redacted ? request.title : requestLabel(request)
  const isPrivate = request.category === 'adult'
  const failed = (e: unknown) => fail(e, isPrivate ? null : label)

  // After "Show to decide" the same row names the title: focus goes to its Approve.
  useEffect(() => {
    if (wantApprove.current && !request.redacted) {
      wantApprove.current = false
      approveRef.current?.focus()
    }
  }, [request.redacted])
  useEffect(() => {
    if (step === 'decline') reasonRef.current?.focus()
    if (step === 'unlock') firstRef.current?.focus()
    if (step === null && refocus.current) {
      refocus.current = false
      ;(declineRef.current ?? showRef.current)?.focus()
    }
  }, [step])

  const runApprove = () => {
    clear()
    approve.mutateAsync([refOf(request)]).then((result) => {
      if (result.decided.includes(request.id) || result.skipped.includes(request.id)) {
        onResolved(item.id)
      }
      feedback([request], result)
    }, failed)
  }

  const runDecline = () => {
    const trimmed = reason.trim()
    if (!trimmed || [...trimmed].length > REASON_MAX) {
      setMissing(true)
      reasonRef.current?.focus()
      return
    }
    clear()
    reject.mutateAsync({ requests: [refOf(request)], reason: trimmed }).then(() => {
      onResolved(item.id)
      if (isPrivate) {
        toast(t('inbox.declinedPrivate'), {
          id: `${PRIVATE_TOAST_PREFIX}declined:${request.id}`,
        })
      } else toast(t('inbox.declined', { title: label }))
    }, failed)
  }

  const cancel = () => {
    refocus.current = true
    wantApprove.current = false
    setStep(null)
    setReason('')
    setMissing(false)
  }

  // A neutral private row: decide only after showing it, never blind.
  if (request.redacted) {
    return (
      <>
        {step !== 'unlock' && (
          <Actions>
            <Button
              ref={showRef}
              size="sm"
              variant="ghost"
              aria-label={t('inbox.private.showLabel', { id: request.id })}
              onClick={() => setStep('unlock')}
            >
              <EyeIcon aria-hidden />
              {t('inbox.private.show')}
            </Button>
          </Actions>
        )}
        {step === 'unlock' && (
          <div
            role="group"
            aria-label={t('inbox.private.group')}
            className="flex basis-full flex-wrap items-center gap-2.5 rounded-card bg-night-2 p-3 text-sm text-text-2"
            onKeyDown={(e) => {
              if (e.key === 'Escape') {
                e.stopPropagation()
                cancel()
              }
            }}
          >
            <EyeIcon aria-hidden className="size-4 shrink-0" />
            <span className="min-w-48 flex-1">{t('inbox.private.confirm')}</span>
            <ActionButton
              ref={firstRef}
              size="sm"
              busy={unlock.isPending}
              onClick={() => {
                // Set before asking: the refetch that names the title may land before
                // the mutation's own callbacks run.
                wantApprove.current = true
                unlock.mutateAsync(true).then(
                  () => setStep(null),
                  (e: unknown) => {
                    wantApprove.current = false
                    failed(e)
                  },
                )
              }}
            >
              {t('inbox.private.confirmShow')}
            </ActionButton>
            <Button size="sm" variant="ghost" onClick={cancel}>
              {t('inbox.cancel')}
            </Button>
          </div>
        )}
        <RowError error={error} />
      </>
    )
  }

  return (
    <>
      {step !== 'decline' && (
        <Actions>
          <ActionButton
            ref={approveRef}
            size="sm"
            variant="ghost"
            busy={approve.isPending}
            aria-label={t('inbox.approveLabel', { title: label })}
            onClick={runApprove}
            icon={<CheckIcon aria-hidden className="text-ok" />}
          >
            {t('inbox.approve')}
          </ActionButton>
          <Button
            ref={declineRef}
            size="sm"
            variant="ghost"
            aria-label={t('inbox.declineLabel', { title: label })}
            onClick={() => setStep('decline')}
          >
            <XIcon aria-hidden />
            {t('inbox.decline')}
          </Button>
        </Actions>
      )}
      {step === 'decline' && (
        <form
          noValidate
          aria-label={t('inbox.declineLabel', { title: label })}
          className="flex basis-full flex-wrap items-center gap-2.5 rounded-card bg-night-2 p-3 text-sm"
          onSubmit={(e) => {
            e.preventDefault()
            runDecline()
          }}
          onKeyDown={(e) => {
            if (e.key === 'Escape') {
              e.stopPropagation()
              cancel()
            }
          }}
        >
          <label htmlFor={reasonId} className="text-text-2">
            {t('inbox.declineReason')}
            <RequiredMark />
          </label>
          <input
            ref={reasonRef}
            id={reasonId}
            value={reason}
            maxLength={REASON_MAX}
            required
            aria-invalid={missing || undefined}
            aria-describedby={missing ? errorId : undefined}
            placeholder={t('inbox.declinePlaceholder', { member: request.member.displayName })}
            onChange={(e) => {
              setReason(e.target.value)
              if (e.target.value.trim()) setMissing(false)
            }}
            className="h-9 min-w-0 flex-1 basis-48 rounded-control border border-line bg-night-0 px-3 text-base text-text placeholder:text-text-3 focus-visible:border-polaris focus-visible:outline-2 focus-visible:outline-polaris/40"
          />
          <ActionButton
            type="submit"
            size="sm"
            className="border-bad/60 text-bad hover:border-bad max-md:h-11"
            busy={reject.isPending}
          >
            {t('inbox.declineSubmit')}
          </ActionButton>
          <Button type="button" size="sm" variant="ghost" className="max-md:h-11" onClick={cancel}>
            {t('inbox.cancel')}
          </Button>
          {missing ? (
            <span id={errorId} className="basis-full text-sm text-bad">
              {t('inbox.declineMissing')}
            </span>
          ) : (
            <span className="basis-full text-xs text-text-3">{t('inbox.declineHint')}</span>
          )}
        </form>
      )}
      <RowError error={error} />
    </>
  )
}

function RetryAction({ item, onResolved }: { item: AttentionItem; onResolved: Done }) {
  const { t } = useTranslation('admin')
  const title = useItemTitle(item)
  const retry = useRetryAcquisition()
  const { error, clear, fail } = useActionError()
  const acquisition = item.acquisition
  if (!acquisition) return null
  const isPrivate = acquisition.category === 'adult'
  // Only an album without a download service has one.
  const requestId = item.albums?.[0]?.requestId
  return (
    <>
      <Actions>
        <ActionButton
          size="sm"
          variant="ghost"
          busy={retry.isPending}
          aria-label={t('inbox.failed.submitLabel', { title })}
          onClick={() => {
            clear()
            retry.mutateAsync(acquisition.id).then(
              () => {
                onResolved(item.id)
                if (isPrivate) {
                  toast(t('inbox.failed.submittedPrivate'), {
                    id: `${PRIVATE_TOAST_PREFIX}retried:${acquisition.id}`,
                  })
                } else toast(t('inbox.failed.submitted', { title }))
              },
              (e: unknown) => fail(e, isPrivate ? null : title),
            )
          }}
          icon={<RotateCwIcon aria-hidden />}
        >
          {t('inbox.failed.submit')}
        </ActionButton>
        <Button asChild size="sm" variant="ghost">
          {acquisition.journey.wishlist ? (
            <Link to={requestId == null ? OPEN_MUSIC : requestLink(requestId)}>
              {t(requestId == null ? 'inbox.albums.all' : 'inbox.albums.open')}
            </Link>
          ) : (
            <Link to={`/admin/downloads?open=${acquisition.id}`}>
              {t('inbox.failed.openDownload')}
            </Link>
          )}
        </Button>
      </Actions>
      <RowError error={error} />
    </>
  )
}

function OpenChoice({
  item,
  open,
  onToggle,
}: {
  item: AttentionItem
  open: boolean
  onToggle: () => void
}) {
  const { t } = useTranslation('admin')
  const title = useItemTitle(item)
  return (
    <Actions>
      <Button
        size="sm"
        variant="ghost"
        aria-expanded={open}
        aria-label={t('inbox.conflict.decideLabel', { title })}
        onClick={onToggle}
      >
        {t('inbox.conflict.decide')}
      </Button>
    </Actions>
  )
}

/** An account of that name is there already: link it, or have none. */
export const hasChoice = ({ conflict }: AttentionItem) =>
  conflict?.kind === 'nameTaken' && conflict.remoteId != null

export function ConflictChoice({ item, onResolved }: { item: AttentionItem; onResolved: Done }) {
  const { t } = useTranslation('admin')
  const decide = useDecideAccount()
  const elevation = useElevation()
  const { error, clear, fail } = useActionError()
  const title = useItemTitle(item)
  const [choice, setChoice] = useState<'link' | 'none'>('link')
  const name = useId()
  const c = item.conflict
  if (!c?.remoteId) return null
  const remoteId = c.remoteId
  const apply = async () => {
    clear()
    try {
      await elevation.run(() =>
        decide.mutateAsync(
          choice === 'link'
            ? { memberId: c.memberId, serviceId: c.serviceId, decision: 'linked', remoteId }
            : { memberId: c.memberId, serviceId: c.serviceId, decision: 'none' },
        ),
      )
      onResolved(item.id)
      toast(
        choice === 'link'
          ? t('inbox.conflict.linked', {
              username: c.username,
              account: c.remoteName ?? remoteId,
              service: c.serviceName,
            })
          : t('inbox.conflict.noAccount', { username: c.username, service: c.serviceName }),
      )
    } catch (e) {
      if (e instanceof ElevationCancelled) return
      fail(e, title)
    }
  }
  return (
    <>
      {/* The choice and its Apply share one line, centred against each other. */}
      <div className="flex basis-full flex-wrap items-center gap-x-4 gap-y-3 md:[&>[data-actions]]:ml-auto">
        <fieldset className="min-w-0 flex-1 basis-64">
          <legend className="sr-only">{t('inbox.conflict.how')}</legend>
          <div className="flex flex-col gap-2 text-sm text-text">
            <label className="flex cursor-pointer items-center gap-2.5">
              <input
                type="radio"
                name={name}
                checked={choice === 'link'}
                onChange={() => setChoice('link')}
                className="size-4 accent-polaris"
              />
              <span>
                {t('inbox.conflict.link', { username: c.username })}{' '}
                <span className="text-text-2">{c.remoteName ?? remoteId}</span>
              </span>
            </label>
            <label className="flex cursor-pointer items-center gap-2.5">
              <input
                type="radio"
                name={name}
                checked={choice === 'none'}
                onChange={() => setChoice('none')}
                className="size-4 accent-polaris"
              />
              {t('inbox.conflict.none', { username: c.username, service: c.serviceName })}
            </label>
          </div>
        </fieldset>
        <Actions>
          <ActionButton
            size="sm"
            variant="ghost"
            busy={decide.isPending}
            onClick={() => void apply()}
            icon={<CheckIcon aria-hidden />}
          >
            {t('inbox.conflict.apply')}
          </ActionButton>
        </Actions>
      </div>
      {choice === 'link' && (
        <MemberLinkEffects serviceId={c.serviceId} memberId={c.memberId} username={c.username} />
      )}
      <RowError error={error} />
      {elevation.dialog}
    </>
  )
}

function ResumeActions({
  item,
  writes,
  onResolved,
}: {
  item: AttentionItem
  writes: PausedWrites
  onResolved: Done
}) {
  const { t } = useTranslation('admin')
  const setPaused = useSetWritesPaused()
  const { error, clear, fail } = useActionError()
  const title = useItemTitle(item)
  const [confirming, setConfirming] = useState(false)

  if (writes.kind === 'accounts') {
    return writes.canResume ? (
      <AccountsResume item={item} writes={writes} onResolved={onResolved} />
    ) : (
      <Actions>
        <Button asChild size="sm" variant="ghost">
          <Link to="/admin/people/admins">{t('inbox.writes.openAdmins')}</Link>
        </Button>
      </Actions>
    )
  }

  const playlists = writes.kind === 'playlists'
  const resume = () => {
    clear()
    setPaused.mutateAsync({ id: writes.serviceId, paused: false }).then(
      () => {
        setConfirming(false)
        onResolved(item.id)
        toast(
          playlists
            ? t('writes.playlists.resumedToast', { name: writes.serviceName })
            : t('inbox.writes.resumed', { service: writes.serviceName }),
        )
      },
      (e: unknown) => {
        setConfirming(false)
        fail(e, title)
      },
    )
  }
  const held = writes.held
  const sendsSomething = held != null && (held.total > 0 || held.stopTotal > 0)
  return (
    <>
      <Actions>
        <ActionButton
          size="sm"
          variant="ghost"
          busy={setPaused.isPending}
          onClick={() => (sendsSomething ? setConfirming(true) : resume())}
          icon={<PlayIcon aria-hidden />}
        >
          {t(playlists ? 'inbox.writes.resumePlaylists' : 'inbox.writes.resume', {
            service: writes.serviceName,
          })}
        </ActionButton>
      </Actions>
      <RowError error={error} />
      <ResumeWritesDialog
        name={writes.serviceName}
        held={confirming && held ? held : null}
        pending={setPaused.isPending}
        onConfirm={resume}
        onCancel={() => setConfirming(false)}
      />
    </>
  )
}

/** Resume a media server's account writes with the plan in view. */
function AccountsResume({
  item,
  writes,
  onResolved,
}: {
  item: AttentionItem
  writes: PausedWrites
  onResolved: Done
}) {
  const { t } = useTranslation('admin')
  const [open, setOpen] = useState(false)
  const plan = useAccountPlan(open ? writes.serviceId : null)
  // The dialog outlives the query by its closing animation.
  const [shown, setShown] = useState(plan.data)
  if (plan.data && plan.data !== shown) setShown(plan.data)
  const confirm = useConfirmAccountPlan(writes.serviceId)
  const elevation = useElevation()
  const errorMessage = useApiErrorMessage()
  const { error, fail } = useActionError()
  const title = useItemTitle(item)
  const run = async () => {
    const fingerprint = plan.data?.fingerprint
    if (!fingerprint) return
    try {
      await elevation.run(() => confirm.mutateAsync(fingerprint))
      setOpen(false)
      onResolved(item.id)
      toast(t('inbox.writes.resumedAccounts', { service: writes.serviceName }))
    } catch (e) {
      if (e instanceof ElevationCancelled) return
      setOpen(false)
      fail(e, title)
    }
  }
  return (
    <>
      <Actions>
        <Button size="sm" variant="ghost" onClick={() => setOpen(true)}>
          <PlayIcon aria-hidden />
          {t('inbox.writes.resumeAccounts', { service: writes.serviceName })}
        </Button>
      </Actions>
      {open && plan.isPending && (
        <p role="status" className="basis-full text-sm text-text-3">
          <UnderWay>{t('inbox.writes.loadingPlan')}</UnderWay>
        </p>
      )}
      <RowError error={error ?? (plan.isError ? errorMessage(plan.error) : null)} />
      {shown && (
        <ConfirmPlanDialog
          plan={shown}
          serviceName={writes.serviceName}
          confirming={open && plan.data ? 'resume' : null}
          pending={confirm.isPending}
          onConfirm={() => void run()}
          onCancel={() => setOpen(false)}
        />
      )}
      {elevation.dialog}
    </>
  )
}
