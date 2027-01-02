import { MessageSquareTextIcon, SendIcon } from 'lucide-react'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import { toast } from 'sonner'

import { type Announcement, useAnnouncements, useTakeBackAnnouncement } from '@/api/announcements'
import { useApiErrorMessage } from '@/api/errors'
import { AnnouncementDialog } from '@/components/Announcement'
import { PageHeader } from '@/components/AppShell'
import { ConfirmDialog } from '@/components/ConfirmDialog'
import { type Column, DataTable } from '@/components/DataTable'
import { EmptyState } from '@/components/EmptyState'
import { StatusChip } from '@/components/StatusChip'
import { Button } from '@/components/ui/button'
import { useStackedTable } from '@/components/useStackedTable'
import { formatAndList, formatDate } from '@/lib/format'
import { useUrlSort } from '@/lib/urlState'

/** Whom it was sent to, in words. */
function Audience({ announcement }: { announcement: Announcement }) {
  const { t } = useTranslation(['admin', 'common'])
  const { audience, members } = announcement
  if (audience.kind === 'everybody') return t('announcements.audience.everybody')
  if (audience.kind === 'categories') {
    return formatAndList(audience.categories.map((c) => t(`common:categories.${c}`)))
  }
  const names = members.map((m) => m.displayName)
  const shown = names.slice(0, 3)
  const more = names.length - shown.length
  return more > 0
    ? t('announcements.andMore', { names: shown.join(', '), count: more })
    : formatAndList(shown)
}

/** Not taken back and not over: on the pages of whoever got it, unless a newer one is. */
const isRunning = ({ takenBackAt, endsAt }: Announcement) =>
  !takenBackAt && !(endsAt && new Date(endsAt) <= new Date())

/** `newer`: one sent later still runs; members who got both see only that one on top. */
function State({ announcement, newer }: { announcement: Announcement; newer: boolean }) {
  const { t } = useTranslation('admin')
  const { takenBackAt, endsAt } = announcement
  if (takenBackAt) {
    return (
      <StatusChip tone="neutral">
        {t('announcements.states.takenBack', { date: formatDate(takenBackAt) })}
      </StatusChip>
    )
  }
  if (!isRunning(announcement)) {
    return <StatusChip tone="neutral">{t('announcements.states.ended')}</StatusChip>
  }
  return (
    <div className="flex max-w-44 flex-col items-start gap-1 max-md:items-end max-md:text-right">
      <StatusChip tone="info">
        {endsAt
          ? t('announcements.states.until', { date: formatDate(endsAt) })
          : t('announcements.states.open')}
      </StatusChip>
      {newer && <span className="text-sm text-text-3">{t('announcements.states.newer')}</span>}
    </div>
  )
}

/** `/admin/people/announcements`: what was sent, taking back, sending again. */
export default function AnnouncementsPage() {
  const { t } = useTranslation('admin')
  const announcements = useAnnouncements()
  const takeBack = useTakeBackAnnouncement()
  const errorMessage = useApiErrorMessage()
  const [reading, setReading] = useState<Announcement | null>(null)
  const [taking, setTaking] = useState<Announcement | null>(null)
  const [sort, setSort] = useUrlSort({ column: 'sent', direction: 'desc' })

  const newest = Math.max(...(announcements.data ?? []).filter(isRunning).map((a) => a.id))

  const newButton = (
    <Button asChild variant="primary">
      <Link to="/admin/people/announcements/new">
        <SendIcon aria-hidden />
        {t('announcements.new')}
      </Link>
    </Button>
  )

  const stacked = useStackedTable()
  const columns: Column<Announcement>[] = [
    {
      id: 'announcement',
      header: t('announcements.columns.announcement'),
      className: 'min-w-44',
      sortValue: (a) => a.title,
      cell: (a) => (
        <div className="flex max-w-md flex-col items-start leading-snug wrap-anywhere">
          <button
            type="button"
            onClick={() => setReading(a)}
            className="cursor-pointer text-left font-medium text-text underline-offset-4 hover:underline"
          >
            {a.title}
          </button>
          <span className="line-clamp-2 text-sm text-text-3">{a.text}</span>
          {stacked && (
            <span className="type-data text-sm text-text-3">
              {formatDate(a.sentAt)} · {t('announcements.by', { name: a.sentBy })}
            </span>
          )}
        </div>
      ),
    },
    {
      id: 'recipients',
      header: t('announcements.columns.recipients'),
      className: 'min-w-32',
      sortValue: (a) => a.recipients,
      cell: (a) => (
        <div className="flex flex-col leading-snug">
          <span className="text-text wrap-anywhere">
            <Audience announcement={a} />
          </span>
          <span className="text-sm text-text-3">
            {[
              t('announcements.reached', { count: a.recipients }),
              a.byEmail && t('announcements.emails', { count: a.emails }),
            ]
              .filter(Boolean)
              .join(' · ')}
          </span>
        </div>
      ),
    },
    {
      id: 'sent',
      stacked,
      header: t('announcements.columns.sent'),
      className: 'w-36 wrap-anywhere',
      sortValue: (a) => a.sentAt,
      cell: (a) => (
        <div className="flex flex-col leading-snug">
          <span className="type-data text-sm text-text-2">{formatDate(a.sentAt)}</span>
          <span className="text-sm text-text-3">{t('announcements.by', { name: a.sentBy })}</span>
        </div>
      ),
    },
    {
      id: 'state',
      header: t('announcements.columns.state'),
      className: 'w-44',
      cell: (a) => <State announcement={a} newer={a.id < newest} />,
    },
    {
      id: 'actions',
      header: t('announcements.columns.actions'),
      align: 'end',
      className: 'w-56',
      cell: (a) => (
        <div className="flex flex-wrap justify-end gap-1">
          <Button asChild size="sm" variant="ghost">
            <Link
              to={`/admin/people/announcements/new?from=${a.id}`}
              aria-label={t('announcements.againLabel', { title: a.title })}
            >
              {t('announcements.again')}
            </Link>
          </Button>
          {!a.takenBackAt && (
            <Button
              size="sm"
              variant="ghost"
              aria-label={t('announcements.takeBackLabel', { title: a.title })}
              onClick={() => setTaking(a)}
            >
              {t('announcements.takeBack')}
            </Button>
          )}
        </div>
      ),
    },
  ]

  return (
    <>
      <PageHeader
        variant="admin"
        title={t('announcements.title')}
        description={t('announcements.description')}
        actions={announcements.data?.length ? newButton : undefined}
      />
      {announcements.data?.length === 0 ? (
        <EmptyState
          icon={MessageSquareTextIcon}
          title={t('announcements.emptyTitle')}
          description={t('announcements.emptyDescription')}
          action={newButton}
        />
      ) : (
        <DataTable
          label={t('announcements.title')}
          columns={columns}
          rows={announcements.data}
          rowKey={(a) => a.id}
          sort={sort}
          onSortChange={setSort}
          loading={announcements.isPending}
          error={announcements.isError ? errorMessage(announcements.error) : null}
          onRetry={() => void announcements.refetch()}
        />
      )}
      <AnnouncementDialog announcement={reading} onClose={() => setReading(null)} />
      <ConfirmDialog
        open={taking !== null}
        onOpenChange={(open) => !open && setTaking(null)}
        title={t('announcements.takeBackTitle', { title: taking?.title ?? '' })}
        description={t(
          taking?.byEmail ? 'announcements.takeBackEmails' : 'announcements.takeBackText',
        )}
        confirmLabel={t('announcements.takeBack')}
        pending={takeBack.isPending}
        onConfirm={() =>
          taking &&
          takeBack.mutate(taking.id, {
            onSuccess: () => {
              setTaking(null)
              toast(t('announcements.takenBack'))
            },
            onError: (error) => toast.error(errorMessage(error)),
          })
        }
      />
    </>
  )
}
