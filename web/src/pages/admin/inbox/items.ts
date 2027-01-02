import {
  AlertTriangleIcon,
  CircleSlashIcon,
  ClockAlertIcon,
  ContactIcon,
  DiscAlbumIcon,
  DiscIcon,
  FileMusicIcon,
  FileQuestionMarkIcon,
  HourglassIcon,
  KeyRoundIcon,
  LibraryIcon,
  LinkIcon,
  ListChecksIcon,
  type LucideIcon,
  OctagonXIcon,
  PauseIcon,
  PlugZapIcon,
  SearchXIcon,
  ShieldAlertIcon,
  UnplugIcon,
  Undo2Icon,
} from 'lucide-react'
import { useTranslation } from 'react-i18next'

import type { AttentionItem, AttentionKind } from '@/api/attention'
import { type AdminRequest, type CategoryName, seasonLabel, unitsLabel } from '@/api/requests'
import { type AdminDocsTopic, serviceErrorTopic } from '@/lib/docs/admin'
import { formatDateTime } from '@/lib/format'
import { failureOf } from '@/lib/services'

/** Icon of each attention kind. */
export const KIND: Record<AttentionKind, LucideIcon> = {
  approval: HourglassIcon,
  album_suggested: DiscAlbumIcon,
  albums_matched: LinkIcon,
  album_question: FileMusicIcon,
  failed: OctagonXIcon,
  stuck: AlertTriangleIcon,
  category_closed: CircleSlashIcon,
  service_failing: UnplugIcon,
  checks_overdue: ClockAlertIcon,
  account_conflict: ShieldAlertIcon,
  account_failed: AlertTriangleIcon,
  account_deviation: Undo2Icon,
  account_without_password: KeyRoundIcon,
  library_unmapped: LibraryIcon,
  library_stale: LibraryIcon,
  album_unlisted: DiscIcon,
  albums_not_found: SearchXIcon,
  own_service_failed: OctagonXIcon,
  own_service_silent: PlugZapIcon,
  own_service_paused: PauseIcon,
  albums_not_recognised: FileQuestionMarkIcon,
  writes_paused: PauseIcon,
  held: PauseIcon,
  account_plan_held: ContactIcon,
  setup: ListChecksIcon,
}

/** The category's name in the admin area: "Private" for the adult category. */
export function useCategoryLabel() {
  const { t } = useTranslation(['admin', 'common'])
  return (category: CategoryName) =>
    category === 'adult' ? t('requests.filters.private') : t(`common:categories.${category}`)
}

/** The albums of a music request that wait for approval: its title is only the artist. */
export const waitingAlbums = (request: AdminRequest) =>
  request.category === 'music' && !request.redacted
    ? unitsLabel(request.items.filter((i) => i.decision === 'pending_approval'))
    : null

/** "Severance S03", "Radiohead – OK Computer", or the neutral line of a private item. */
function itemTitle(item: AttentionItem, t: (key: string, o?: object) => string): string {
  const { request, acquisition } = item
  if (request) {
    const albums = waitingAlbums(request)
    return albums ? `${request.title} – ${albums}` : request.title
  }
  if (acquisition) {
    const unit = acquisition.album?.title ?? seasonLabel([acquisition.season])
    return unit && !acquisition.redacted
      ? acquisition.album
        ? `${acquisition.title} – ${unit}`
        : `${acquisition.title} ${unit}`
      : acquisition.title
  }
  const w = item.writes
  switch (item.kind) {
    case 'category_closed':
      return t('inbox.closed.title', { category: item.category?.category ?? '' })
    case 'service_failing': {
      const s = item.service
      if (!s) return t('inbox.service.private')
      return failureOf(s.error) === 'unreachable'
        ? t('inbox.service.unreachable', { service: s.serviceName })
        : t('inbox.service.attention', { service: s.serviceName })
    }
    case 'checks_overdue':
      return t('inbox.overdue.title', { when: item.since ? formatDateTime(item.since) : '' })
    case 'account_conflict':
      return t('inbox.conflict.title', {
        service: item.conflict?.serviceName,
        username: item.conflict?.username,
      })
    case 'account_failed':
      return t('inbox.accountFailed.title', {
        service: item.accountFailure?.serviceName,
        username: item.accountFailure?.username,
      })
    case 'account_deviation':
      return t('inbox.deviation.title', {
        service: item.deviation?.serviceName,
        username: item.deviation?.username,
      })
    case 'account_without_password':
      return t('inbox.withoutPassword.title', {
        service: item.withoutPassword?.serviceName,
        username: item.withoutPassword?.username,
      })
    case 'library_unmapped':
      return item.library?.name ?? ''
    case 'library_stale':
      return t('inbox.stale.title', {
        category: item.staleLibrary?.category,
        service: item.staleLibrary?.serviceName,
      })
    case 'album_unlisted':
      return t('inbox.album.title', { artist: item.album?.artist, album: item.album?.album })
    case 'album_suggested':
      return item.albumNote?.title
        ? t('inbox.missing.title', { artist: item.albumNote.artist, album: item.albumNote.title })
        : t('inbox.missing.untitled', { artist: item.albumNote?.artist })
    case 'album_question':
      return item.albumQuestion ? albumName(item.albumQuestion) : ''
    case 'albums_matched':
      return t('inbox.matches.title', { count: item.count ?? 0 })
    case 'albums_not_found':
      return t('inbox.notFound.title', { count: item.count ?? 0 })
    case 'own_service_failed':
      return t('inbox.ownFailed.title', {
        service: item.ownService,
        ...(item.count ? { count: item.count } : {}),
      })
    case 'own_service_silent':
      return t(item.since ? 'inbox.ownSilent.title' : 'inbox.ownSilent.never', {
        service: item.ownService,
      })
    case 'own_service_paused':
      return t('inbox.ownPaused.title', { service: item.ownService })
    case 'albums_not_recognised':
      return t('inbox.notRecognised.title', { count: item.count ?? 0 })
    case 'held':
    case 'writes_paused':
      return t(`inbox.writes.${w?.kind ?? 'source'}Title`, { service: w?.serviceName })
    case 'account_plan_held':
      return t('inbox.plan.title', { service: item.plan?.serviceName })
    case 'setup':
      return t('inbox.setup.title')
    default:
      return ''
  }
}

export const requestLink = (id: number) => `/admin/requests?open=${id}`

/** "Radiohead – OK Computer". */
export const albumName = ({ artist, title }: { artist: string; title: string }) =>
  `${artist} – ${title}`

/** Whether an item is about Starr's own sorter, not about a service the admin runs. */
export const aboutSorter = (item: AttentionItem) => item.ownServiceRole === 'sorter'

/** The title as a translated line, with category names spelled out. */
export function useItemTitle(item: AttentionItem): string {
  const { t } = useTranslation('admin')
  const category = useCategoryLabel()
  if (item.kind === 'category_closed' && item.category) {
    return t('inbox.closed.title', { category: category(item.category.category) })
  }
  if (item.kind === 'library_stale' && item.staleLibrary) {
    return t('inbox.stale.title', {
      category: category(item.staleLibrary.category),
      service: item.staleLibrary.serviceName,
    })
  }
  return itemTitle(
    aboutSorter(item) ? { ...item, ownService: t('sorter.subject') } : item,
    t as (key: string, o?: object) => string,
  )
}

/** The page that helps with an item, if there is one: under its arrow, the row stays quiet. */
export function itemTopic(item: AttentionItem): AdminDocsTopic | null {
  switch (item.kind) {
    case 'failed':
      if (item.acquisition?.errorCode === 'version_unsupported') return 'olderVersions'
      // The page is about sources that download.
      return item.acquisition?.journey.wishlist ? null : 'nothingArrives'
    case 'category_closed':
      return 'requestsClosed'
    case 'service_failing':
      return serviceErrorTopic(item.service?.error)
    case 'own_service_failed':
    case 'own_service_silent':
    case 'own_service_paused':
      return aboutSorter(item) ? 'sorterTrouble' : 'ownService'
    case 'albums_matched':
    case 'albums_not_recognised':
      return 'tagFiles'
    case 'account_plan_held':
      return 'planWaits'
    default:
      return null
  }
}

/** What a failed or stuck download says itself; nothing of a private one. */
export const reasonOf = ({ kind, acquisition }: AttentionItem) =>
  !acquisition || acquisition.redacted
    ? null
    : (kind === 'failed'
        ? [acquisition.lastError, acquisition.errorCode].filter(Boolean).join('\n')
        : acquisition.sourceMessage) || null

/** A service's errors after which Starr tries again. */
export const KEEPS_TRYING = ['transient', 'throttled']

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
    case 'own_service_failed':
      return (
        aboutSorter(item) || (item.albums?.length ?? 0) > 0 || Boolean(item.message && item.count)
      )
    case 'stuck':
    case 'own_service_silent':
    case 'albums_not_recognised':
      return true
    default:
      return false
  }
}

/** An account of that name is there already: link it, or have none. */
export const hasChoice = ({ conflict }: AttentionItem) =>
  conflict?.kind === 'nameTaken' && conflict.remoteId != null
