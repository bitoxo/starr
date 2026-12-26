import { ExternalLinkIcon } from 'lucide-react'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import { z } from 'zod'

import { useCategories } from '@/api/categories'
import { useApiErrorMessage } from '@/api/errors'
import { useWishlist, type WishlistAlbum } from '@/api/requests'
import { PageHeader } from '@/components/AppShell'
import { type Column, DataTable } from '@/components/DataTable'
import { PosterThumb } from '@/components/PosterThumb'
import { AcquisitionStateChip } from '@/components/RequestStatus'
import { StateCell, ThumbSlot } from '@/components/RowCells'
import { Segmented } from '@/components/Segmented'
import { Button } from '@/components/ui/button'
import { inboxLink } from '@/lib/attention'
import { formatDateTime, formatReleaseDay, formatRelative } from '@/lib/format'
import { useUrlSort, useUrlState } from '@/lib/urlState'

import { ReasonDialog } from './ReasonDialog'

/*
 * The wishlist: approved albums the music server does not have yet. Starr searches for nothing
 * here; the admin adds the files, and an album leaves the list once the server has it.
 */

const SHOW = ['all', 'released', 'upcoming'] as const
type Show = (typeof SHOW)[number]

export default function WishlistPage() {
  const { t } = useTranslation(['admin', 'common', 'member'])
  const errorMessage = useApiErrorMessage()
  const wishlist = useWishlist()
  const categories = useCategories()
  const [show, setShow] = useUrlState<Show>('show', z.enum(SHOW), 'all')
  const [sort, setSort] = useUrlSort()
  const [query, setQuery] = useUrlState('q', z.string(), '')
  const [revoking, setRevoking] = useState<WishlistAlbum | null>(null)
  const music = categories.data?.find((c) => c.category === 'music')
  const notChosen = music !== undefined && music.source?.adapterType !== 'wishlist'
  const list = wishlist.data?.filter((a) => show === 'all' || a.released === (show === 'released'))
  const count = revoking?.requests.length ?? 1
  const others = revoking?.requests.some((r) => r.otherAlbums > 0)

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
            <span className="text-sm text-text-3">
              {[
                a.primaryType && t(`member:music.types.${a.primaryType}`),
                ...a.secondaryTypes.map((s) => t(`member:music.secondary.${s}`)),
              ]
                .filter(Boolean)
                .join(' · ')}
            </span>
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
          <AcquisitionStateChip state={a.state} wishlist />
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
      // Side by side where there is room, one above the other on a small desktop.
      className: 'xl:w-56',
      cell: (a) => (
        <div className="flex items-center justify-end gap-1 md:max-xl:flex-col md:max-xl:items-end md:max-xl:gap-0">
          {a.musicbrainzUrl && (
            <Button asChild size="sm" variant="ghost">
              <a
                href={a.musicbrainzUrl}
                target="_blank"
                rel="noreferrer"
                aria-label={t('wishlist.musicbrainzLabel', { title: a.title })}
              >
                {t('wishlist.musicbrainz')}
                <ExternalLinkIcon aria-hidden />
              </a>
            </Button>
          )}
          <Button
            size="sm"
            variant="ghost"
            aria-label={t('wishlist.withdrawLabel', { title: a.title })}
            onClick={() => setRevoking(a)}
          >
            {t('wishlist.withdraw')}
          </Button>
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
            options={SHOW}
            value={show}
            onChange={setShow}
            render={(s) => t(`wishlist.filters.${s}`)}
          />
        }
        empty={show !== 'all' || query ? t('requests.noMatchesDescription') : t('wishlist.empty')}
      />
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
