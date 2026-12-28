import { ExternalLinkIcon } from 'lucide-react'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import { toast } from 'sonner'
import { z } from 'zod'

import { useCategories } from '@/api/categories'
import { useApiErrorMessage } from '@/api/errors'
import { useUnmarkArrived, useWishlist, type WishlistAlbum } from '@/api/requests'
import { ActionButton } from '@/components/ActionButton'
import { PageHeader } from '@/components/AppShell'
import { type Column, DataTable } from '@/components/DataTable'
import { PosterThumb } from '@/components/PosterThumb'
import { AcquisitionStateChip } from '@/components/RequestStatus'
import { StateCell, ThumbSlot } from '@/components/RowCells'
import { Segmented } from '@/components/Segmented'
import { StateChip } from '@/components/StateChip'
import { Button } from '@/components/ui/button'
import { inboxLink } from '@/lib/attention'
import { formatDateTime, formatReleaseDay, formatRelative } from '@/lib/format'
import { reportState } from '@/lib/states'
import { useUrlSort, useUrlState } from '@/lib/urlState'

import { LibraryCheck } from './LibraryCheck'
import { MarkArrivedDialog } from './MarkArrivedDialog'
import { ReasonDialog } from './ReasonDialog'
import { WishlistExport } from './WishlistExport'

/*
 * The wishlist: approved albums the music server does not have yet. Starr searches for nothing
 * here; the admin adds the files, and an album leaves the list once the server has it, or once
 * the admin says so. Those marked by hand have a view of their own, to take that back, and so
 * have those Starr matched on its own with an album that has no MusicBrainz ID.
 */

const SHOW = ['all', 'released', 'upcoming', 'not_found', 'attention', 'matched', 'marked'] as const
type Show = (typeof SHOW)[number]
/** Views that are offered only while there is something in them (or a link asks for them). */
const ON_DEMAND: readonly Show[] = ['not_found', 'attention', 'matched', 'marked']

function shownIn(show: Show, album: WishlistAlbum): boolean {
  // Starr matched it on its own, or an admin said that it is there.
  if (album.marked) return show === (album.matched?.automatic ? 'matched' : 'marked')
  switch (show) {
    case 'all':
      return true
    case 'not_found':
      // Delivered before: that says more, and is what needs doing.
      return album.report?.status === 'not_found' && !album.notRecognised
    case 'attention':
      return album.needsAttention
    case 'matched':
    case 'marked':
      return false
    default:
      return album.released === (show === 'released')
  }
}

/**
 * What a service the admin runs says about an album: its state, its own words, and when. `beside`
 * the album's own state, where "on the list" would contradict it.
 */
function Reported({
  report,
  beside = false,
}: {
  report: NonNullable<WishlistAlbum['report']>
  beside?: boolean
}) {
  const { t } = useTranslation('admin')
  const state = reportState(report)
  const onList = state.key === 'onList'
  return (
    <>
      {!(beside && onList) && <StateChip state={state} />}
      {((report.status === 'accepted' && beside) ||
        report.status === 'not_found' ||
        report.status === 'unavailable' ||
        report.status === 'failed') && (
        <span className="text-sm text-text-2">{t(`wishlist.report.${report.status}`)}</span>
      )}
      {report.message && (
        <span className="max-w-full text-sm break-words text-text-2">{report.message}</span>
      )}
      <time dateTime={report.at} title={formatDateTime(report.at)} className="text-sm text-text-3">
        {t('wishlist.report.at', { when: formatRelative(report.at) })}
      </time>
    </>
  )
}

export default function WishlistPage() {
  const { t } = useTranslation(['admin', 'common', 'member'])
  const errorMessage = useApiErrorMessage()
  const wishlist = useWishlist()
  const categories = useCategories({ poll: true })
  const [show, setShow] = useUrlState<Show>('show', z.enum(SHOW), 'all')
  const [sort, setSort] = useUrlSort()
  const [query, setQuery] = useUrlState('q', z.string(), '')
  const [revoking, setRevoking] = useState<WishlistAlbum | null>(null)
  const [arrived, setArrived] = useState<WishlistAlbum | null>(null)
  const unmark = useUnmarkArrived()
  const music = categories.data?.find((c) => c.category === 'music')
  const notChosen = music !== undefined && music.source?.adapterType !== 'wishlist'
  const list = wishlist.data?.filter((a) => shownIn(show, a))
  const types = (a: Pick<WishlistAlbum, 'primaryType' | 'secondaryTypes'>) =>
    [
      a.primaryType && t(`member:music.types.${a.primaryType}`),
      ...a.secondaryTypes.map((s) => t(`member:music.secondary.${s}`)),
    ]
      .filter(Boolean)
      .join(' · ')
  const count = revoking?.requests.length ?? 1
  const others = revoking?.requests.some((r) => r.otherAlbums > 0)

  const putBack = async (album: WishlistAlbum) => {
    try {
      await unmark.mutateAsync(album.id)
      toast(
        t(album.requests.length > 0 ? 'wishlist.backDone' : 'wishlist.backGone', {
          title: album.title,
        }),
      )
    } catch (error) {
      toast.error(errorMessage(error))
    }
  }

  const columns: Column<WishlistAlbum>[] = [
    {
      id: 'album',
      header: t('wishlist.columns.album'),
      sortValue: (a) => `${a.artist} ${a.title}`,
      className: 'min-w-44 xl:min-w-64',
      cell: (a) => (
        <div className="flex items-center gap-3">
          <ThumbSlot size="table" aria-hidden>
            <PosterThumb file={a.cover} title={a.title} category="music" fill />
          </ThumbSlot>
          <div className="flex min-w-0 flex-col leading-tight">
            <span className="font-semibold text-text">{a.title}</span>
            <span className="text-sm text-text-2">{a.artist}</span>
            <span className="text-sm text-text-3">{types(a)}</span>
          </div>
        </div>
      ),
    },
    {
      id: 'release',
      header: t('wishlist.columns.release'),
      sortValue: (a) => a.releaseDate,
      className: 'w-40',
      cell: (a) => (
        <div className="flex flex-col leading-tight max-md:text-right">
          <span className="type-data text-sm text-text-2">
            {a.releaseDate
              ? formatReleaseDay(a.releaseDate, a.releaseDatePrecision)
              : t('wishlist.dateUnknown')}
          </span>
          {!a.released && (
            <span className="text-sm text-text-3">{t('wishlist.filters.upcoming')}</span>
          )}
        </div>
      ),
    },
    {
      id: 'members',
      header: t('wishlist.columns.members'),
      className: 'w-44',
      cell: (a) => (
        <ul className="flex flex-col gap-0.5 max-md:text-right">
          {a.requests.map((r) => (
            <li key={r.id}>
              <Link
                to={`/admin/requests?open=${r.id}`}
                className="text-sm text-text hover:underline"
                aria-label={t('wishlist.openRequest', { name: r.member.displayName })}
              >
                {r.member.displayName}
              </Link>
            </li>
          ))}
        </ul>
      ),
    },
    {
      id: 'since',
      header: t('wishlist.columns.since'),
      sortValue: (a) => a.since,
      className: 'w-36',
      cell: (a) => (
        <time
          dateTime={a.since}
          title={formatDateTime(a.since)}
          className="type-data text-sm text-text-2"
        >
          {formatRelative(a.since)}
        </time>
      ),
    },
    {
      id: 'state',
      header: t('wishlist.columns.state'),
      className: 'w-44',
      cell: (a) => (
        <StateCell>
          {(a.state !== 'submitted' || !a.report) && (
            <AcquisitionStateChip state={a.state} wishlist tracks={a.tracks} />
          )}
          {a.report && !a.marked && !(a.notRecognised && a.report.status === 'not_found') && (
            <Reported report={a.report} beside={a.state !== 'submitted'} />
          )}
          {a.notRecognised && a.deliveredAt && (
            <span className="text-sm text-warn">
              {t(a.scannedAt ? 'wishlist.notShown' : 'wishlist.notRecognised', {
                when: formatRelative(a.deliveredAt),
              })}
            </span>
          )}
          {a.matched && (
            <span className="text-sm break-words text-text-2">
              {t('wishlist.matched.as', {
                title: a.matched.title,
                service: a.matched.service ?? t('wishlist.matched.removedServer'),
                details: [
                  a.matched.year,
                  a.matched.tracks != null && t('member:music.tracks', { count: a.matched.tracks }),
                ]
                  .filter(Boolean)
                  .join(', '),
                context: a.matched.year || a.matched.tracks != null ? undefined : 'bare',
              })}
            </span>
          )}
          {a.marked && !a.matched?.automatic && (
            <span className="text-sm text-text-2">
              {t('wishlist.markedBy', {
                name: a.marked.by,
                when: formatDateTime(a.marked.at),
              })}
            </span>
          )}
          {a.state === 'failed' && (
            <Link
              to={inboxLink(`failed:${a.id}`)}
              className="text-sm text-text-2 underline-offset-4 hover:underline"
            >
              {t('wishlist.failed')}
            </Link>
          )}
        </StateCell>
      ),
    },
    {
      id: 'actions',
      header: t('wishlist.columns.actions'),
      align: 'end',
      // Side by side where there is room; on a phone and a small desktop they wrap.
      className: 'md:w-36 xl:w-64',
      cell: (a) => (
        <div className="flex flex-wrap items-center justify-end gap-1 xl:flex-nowrap">
          {a.musicbrainzUrl && (
            <Button asChild size="sm" variant="ghost">
              <a
                href={a.musicbrainzUrl}
                target="_blank"
                rel="noreferrer"
                aria-label={t('wishlist.musicbrainzLabel', { title: a.title })}
              >
                <span className="md:hidden">{t('wishlist.musicbrainz')}</span>
                <ExternalLinkIcon aria-hidden />
              </a>
            </Button>
          )}
          {a.marked ? (
            <ActionButton
              size="sm"
              busy={unmark.isPending && unmark.variables === a.id}
              blocked={unmark.isPending}
              aria-label={t(
                a.matched?.automatic ? 'wishlist.matched.undoLabel' : 'wishlist.putBackLabel',
                { title: a.title },
              )}
              onClick={() => void putBack(a)}
            >
              {t(a.matched?.automatic ? 'wishlist.matched.undo' : 'wishlist.putBack')}
            </ActionButton>
          ) : (
            <>
              <Button
                size="sm"
                aria-label={t('wishlist.arrived.label', { title: a.title })}
                onClick={() => setArrived(a)}
              >
                {t('wishlist.arrived.action')}
              </Button>
              <Button
                size="sm"
                variant="ghost"
                aria-label={t('wishlist.withdrawLabel', { title: a.title })}
                onClick={() => setRevoking(a)}
              >
                {t('wishlist.withdraw')}
              </Button>
            </>
          )}
        </div>
      ),
    },
  ]

  return (
    <>
      <PageHeader
        variant="admin"
        title={t('wishlist.title')}
        description={t('wishlist.description')}
        actions={<LibraryCheck servers={music?.consumers ?? []} />}
      />
      {notChosen && (
        <div role="note" className="mb-5 flex flex-wrap items-center gap-3">
          <p className="max-w-prose text-sm text-text-2">{t('wishlist.notChosen')}</p>
          <Button asChild size="sm">
            <Link to="/admin/media/categories/music">{t('wishlist.toCategory')}</Link>
          </Button>
        </div>
      )}
      <DataTable<WishlistAlbum>
        label={t('wishlist.title')}
        columns={columns}
        rows={list}
        rowKey={(a) => a.id}
        loading={wishlist.isPending}
        error={wishlist.isError ? errorMessage(wishlist.error) : null}
        onRetry={() => void wishlist.refetch()}
        sort={sort}
        onSortChange={setSort}
        search={{
          label: t('wishlist.filters.search'),
          value: query,
          onChange: setQuery,
          matches: (a, q) => {
            const needle = q.toLowerCase()
            return [
              a.title,
              a.artist,
              ...a.requests.flatMap((r) => [r.member.displayName, r.member.username]),
            ].some((v) => v.toLowerCase().includes(needle))
          },
        }}
        filters={
          <Segmented<Show>
            label={t('wishlist.filters.label')}
            options={SHOW.filter(
              (s) =>
                !ON_DEMAND.includes(s) ||
                show === s ||
                wishlist.data?.some((album) => shownIn(s, album)),
            )}
            value={show}
            onChange={setShow}
            render={(s) => t(`wishlist.filters.${s}`)}
          />
        }
        tools={(shown) => <WishlistExport albums={shown} types={types} />}
        empty={
          (show === 'marked' || show === 'matched') && !query
            ? t(show === 'marked' ? 'wishlist.emptyMarked' : 'wishlist.matched.empty')
            : show !== 'all' || query
              ? t('requests.noMatchesDescription')
              : t('wishlist.empty')
        }
      />
      <MarkArrivedDialog album={arrived} onClose={() => setArrived(null)} />
      <ReasonDialog
        action="revoke"
        requests={
          revoking?.requests.map((r) => ({
            id: r.id,
            member: r.member,
            title: `${revoking.artist} – ${revoking.title}`,
          })) ?? null
        }
        description={[
          t('wishlist.withdrawText', { count, title: revoking?.title }),
          // Requests are revoked whole, not album by album: name what else goes.
          others && t('wishlist.withdrawOthers', { count }),
        ]
          .filter(Boolean)
          .join(' ')}
        onDone={() => setRevoking(null)}
      />
    </>
  )
}
