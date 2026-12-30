import {
  AlertTriangleIcon,
  CircleSlashIcon,
  ClockAlertIcon,
  ContactIcon,
  DiscAlbumIcon,
  DiscIcon,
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

import { useAcquisitionServices } from '@/api/acquisitionServices'
import type { AttentionItem, AttentionKind } from '@/api/attention'
import { type CategoryName, seasonLabel } from '@/api/requests'
import type { StatusTone } from '@/components/StatusChip'
import { type AdminDocsTopic, serviceErrorTopic } from '@/lib/docs/admin'
import { formatDateTime } from '@/lib/format'
import { failureOf } from '@/lib/services'

/** Icon and tone of each attention kind (plain chips). */
export const KIND: Record<AttentionKind, { icon: LucideIcon; tone: StatusTone }> = {
  approval: { icon: HourglassIcon, tone: 'info' },
  album_suggested: { icon: DiscAlbumIcon, tone: 'info' },
  albums_matched: { icon: LinkIcon, tone: 'info' },
  failed: { icon: OctagonXIcon, tone: 'bad' },
  stuck: { icon: AlertTriangleIcon, tone: 'warn' },
  category_closed: { icon: CircleSlashIcon, tone: 'warn' },
  service_failing: { icon: UnplugIcon, tone: 'bad' },
  checks_overdue: { icon: ClockAlertIcon, tone: 'warn' },
  account_conflict: { icon: ShieldAlertIcon, tone: 'warn' },
  account_failed: { icon: AlertTriangleIcon, tone: 'bad' },
  account_deviation: { icon: Undo2Icon, tone: 'info' },
  account_without_password: { icon: KeyRoundIcon, tone: 'warn' },
  library_unmapped: { icon: LibraryIcon, tone: 'warn' },
  library_stale: { icon: LibraryIcon, tone: 'warn' },
  album_unlisted: { icon: DiscIcon, tone: 'warn' },
  albums_not_found: { icon: SearchXIcon, tone: 'warn' },
  own_service_failed: { icon: OctagonXIcon, tone: 'bad' },
  own_service_silent: { icon: PlugZapIcon, tone: 'warn' },
  own_service_paused: { icon: PauseIcon, tone: 'warn' },
  albums_not_recognised: { icon: FileQuestionMarkIcon, tone: 'warn' },
  writes_paused: { icon: PauseIcon, tone: 'warn' },
  held: { icon: PauseIcon, tone: 'warn' },
  account_plan_held: { icon: ContactIcon, tone: 'warn' },
  setup: { icon: ListChecksIcon, tone: 'neutral' },
}

/** The category's name in the admin area: "Private" for the adult category. */
export function useCategoryLabel() {
  const { t } = useTranslation(['admin', 'common'])
  return (category: CategoryName) =>
    category === 'adult' ? t('requests.filters.private') : t(`common:categories.${category}`)
}

/** "Severance S03", "Radiohead – OK Computer", or the neutral line of a private item. */
function itemTitle(item: AttentionItem, t: (key: string, o?: object) => string): string {
  const { request, acquisition } = item
  if (request) return request.title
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

/** Whether an item is about Starr's own sorter, not about a service the admin runs. */
export function useAboutSorter(item: AttentionItem): boolean {
  // The item has only the name, which is unique.
  const enabled = item.kind === 'own_service_failed' || item.kind === 'own_service_silent'
  const services = useAcquisitionServices({ enabled }).data
  return (
    item.kind === 'own_service_paused' ||
    (enabled && services?.some((s) => s.role === 'sorter' && s.name === item.ownService) === true)
  )
}

/** The title as a translated line, with category names spelled out. */
export function useItemTitle(item: AttentionItem): string {
  const { t } = useTranslation('admin')
  const category = useCategoryLabel()
  const sorter = useAboutSorter(item)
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
    sorter ? { ...item, ownService: t('sorter.subject') } : item,
    t as (key: string, o?: object) => string,
  )
}

/** The page that helps with an item, if there is one; for its details, the rows stay quiet. */
export function itemTopic(item: AttentionItem, sorter: boolean): AdminDocsTopic | null {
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
      return sorter ? 'sorterTrouble' : 'ownService'
    case 'albums_matched':
    case 'albums_not_recognised':
      return 'tagFiles'
    case 'account_plan_held':
      return 'planWaits'
    default:
      return null
  }
}
