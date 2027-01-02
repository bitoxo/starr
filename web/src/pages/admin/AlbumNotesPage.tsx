import { useTranslation } from 'react-i18next'
import { z } from 'zod'

import { type AdminAlbumNote, type AlbumNoteNumbers, useAlbumNotes } from '@/api/albumNotes'
import { useApiErrorMessage } from '@/api/errors'
import { useNoteDetails, useNoteTitle } from '@/components/albumNotes/facts'
import { PageHeader } from '@/components/AppShell'
import { type Column, DataTable } from '@/components/DataTable'
import { StateCell } from '@/components/RowCells'
import { Segmented } from '@/components/Segmented'
import { StatusChip } from '@/components/StatusChip'
import { Button } from '@/components/ui/button'
import { NOTE } from '@/lib/albumNotes'
import { formatDateTime, formatNumber, formatRelative } from '@/lib/format'
import { useUrlSort, useUrlState } from '@/lib/urlState'

import { AlbumNoteDialog } from './AlbumNoteDialog'

/*
 * Albums members miss that MusicBrainz does not have yet. Starr looks for them by itself; here an
 * admin helps where only a person can tell which album is meant.
 */

const SHOW = ['open', 'found', 'closed', 'all'] as const
type Show = (typeof SHOW)[number]

const NUMBERS = ['made', 'open', 'found', 'foundWithin30Days', 'foundWithin90Days'] as const

/** What came of the notes, counted on this server. */
function Numbers({ numbers }: { numbers: AlbumNoteNumbers }) {
  const { t } = useTranslation('admin')
  return (
    <section aria-label={t('albumNotes.numbers.title')} className="mb-6">
      <dl className="flex flex-wrap gap-x-8 gap-y-3">
        {NUMBERS.map((key) => (
          <div key={key} className="flex flex-col-reverse">
            <dt className="text-sm text-text-3">{t(`albumNotes.numbers.${key}`)}</dt>
            <dd className="type-data text-xl font-semibold text-text">
              {formatNumber(numbers[key])}
            </dd>
          </div>
        ))}
      </dl>
      <p className="mt-2 text-sm text-text-3">{t('albumNotes.numbers.hint')}</p>
    </section>
  )
}

export default function AlbumNotesPage() {
  const { t } = useTranslation(['admin', 'member'])
  const errorMessage = useApiErrorMessage()
  const query = useAlbumNotes()
  const titleOf = useNoteTitle()
  const detailsOf = useNoteDetails()
  const [show, setShow] = useUrlState<Show>('show', z.enum(SHOW), 'open')
  const [sort, setSort] = useUrlSort()
  const [search, setSearch] = useUrlState('q', z.string(), '')
  const [openId, setOpenId] = useUrlState('open', z.coerce.number().int().nonnegative(), 0)
  const notes = query.data?.notes
  const opened = notes?.find((n) => n.id === openId) ?? null

  const columns: Column<AdminAlbumNote>[] = [
    {
      id: 'album',
      header: t('albumNotes.columns.album'),
      sortValue: (n) => `${n.artist} ${n.title ?? ''}`,
      className: 'min-w-44 wrap-anywhere xl:min-w-64',
      cell: (n) => (
        <div className="flex min-w-0 flex-col leading-tight">
          <span className="font-semibold text-text">{titleOf(n)}</span>
          <span className="text-sm text-text-2">{n.artist}</span>
          <span className="type-data text-sm text-text-3">{detailsOf(n)}</span>
        </div>
      ),
    },
    {
      id: 'members',
      header: t('albumNotes.columns.members'),
      className: 'w-56 min-w-32 wrap-anywhere',
      cell: (n) => (
        <ul className="flex flex-col gap-0.5 max-md:text-right">
          {n.members.map((m) => (
            <li key={m.member.id} className="text-sm text-text">
              {m.member.displayName}
              {n.state === 'found' && (
                <span className="text-text-3"> · {t(`albumNotes.member.${m.state}`)}</span>
              )}
            </li>
          ))}
        </ul>
      ),
    },
    {
      id: 'since',
      header: t('albumNotes.columns.since'),
      sortValue: (n) => n.createdAt,
      className: 'w-36',
      cell: (n) => (
        <time
          dateTime={n.createdAt}
          title={formatDateTime(n.createdAt)}
          className="type-data text-sm text-text-2"
        >
          {formatRelative(n.createdAt)}
        </time>
      ),
    },
    {
      id: 'state',
      header: t('albumNotes.columns.state'),
      className: 'w-56',
      cell: (n) => {
        const { tone, icon } = NOTE[n.state]
        return (
          <StateCell>
            {n.suggestions.length > 0 ? (
              <StatusChip tone="warn">
                {t('albumNotes.suggested', { count: n.suggestions.length })}
              </StatusChip>
            ) : (
              <StatusChip tone={tone} icon={icon}>
                {t(`albumNotes.state.${n.state}`)}
              </StatusChip>
            )}
            {n.nextCheckAt && (
              <span className="text-sm text-text-3">
                {t('albumNotes.nextCheck', { when: formatRelative(n.nextCheckAt) })}
              </span>
            )}
          </StateCell>
        )
      },
    },
    {
      id: 'actions',
      header: t('albumNotes.columns.actions'),
      align: 'end',
      className: 'w-28',
      cell: (n) => (
        <Button
          size="sm"
          variant="ghost"
          aria-label={t('albumNotes.openLabel', { title: titleOf(n) })}
          onClick={() => setOpenId(n.id)}
        >
          {t('albumNotes.open')}
        </Button>
      ),
    },
  ]

  return (
    <>
      <PageHeader
        variant="admin"
        title={t('albumNotes.title')}
        description={t('albumNotes.description')}
      />
      {query.data && <Numbers numbers={query.data.numbers} />}
      <DataTable<AdminAlbumNote>
        label={t('albumNotes.title')}
        columns={columns}
        rows={notes?.filter((n) => show === 'all' || n.state === show)}
        rowKey={(n) => n.id}
        loading={query.isPending}
        error={query.isError && !query.data ? errorMessage(query.error) : null}
        onRetry={() => void query.refetch()}
        sort={sort}
        onSortChange={setSort}
        search={{
          label: t('albumNotes.filters.search'),
          value: search,
          onChange: setSearch,
          matches: (n, q) =>
            [n.title ?? '', n.artist, ...n.members.map((m) => m.member.displayName)].some((v) =>
              v.toLowerCase().includes(q.toLowerCase()),
            ),
        }}
        filters={
          <Segmented<Show>
            label={t('albumNotes.filters.label')}
            options={SHOW}
            value={show}
            onChange={setShow}
            render={(s) => t(`albumNotes.filters.${s}`)}
          />
        }
        empty={
          show !== 'open' || search ? t('requests.noMatchesDescription') : t('albumNotes.empty')
        }
      />
      <AlbumNoteDialog
        note={opened}
        others={
          notes?.filter(
            (n) =>
              opened && n.state === 'open' && n.id !== opened.id && n.artistId === opened.artistId,
          ) ?? []
        }
        onClose={() => setOpenId(0)}
      />
    </>
  )
}
