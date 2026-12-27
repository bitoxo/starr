import { InfoIcon, SendIcon } from 'lucide-react'
import { type FormEvent, useId, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, Navigate, useSearchParams } from 'react-router'
import { toast } from 'sonner'

import {
  type Announcement,
  type AnnouncementAudience,
  KEPT_DAYS,
  LINK_MAX,
  TEXT_MAX,
  TITLE_MAX,
  useAnnouncementReach,
  useAnnouncements,
  useSendAnnouncement,
} from '@/api/announcements'
import { type CategoryName, useCategories } from '@/api/categories'
import { useApiErrorMessage } from '@/api/errors'
import { useMembers } from '@/api/members'
import { ActionButton } from '@/components/ActionButton'
import { AnnouncementBody, AnnouncementStripView } from '@/components/Announcement'
import { PageHeader } from '@/components/AppShell'
import { FormField, RequiredMark } from '@/components/FormField'
import { ErrorNotice } from '@/components/members'
import { MultiSelect } from '@/components/MultiSelect'
import { QueryError } from '@/components/QueryError'
import { Segmented } from '@/components/Segmented'
import { Skeleton } from '@/components/Skeleton'
import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import { Switch } from '@/components/ui/switch'
import { UnsavedChangesGuard } from '@/components/UnsavedChanges'
import { cn } from '@/lib/utils'

const LIST = '/admin/people/announcements'
const AUDIENCES = ['everybody', 'categories', 'members'] as const
/** For how long a new one is shown unless the admin says otherwise. */
const SHOWN_DAYS = 7

type AudienceKind = (typeof AUDIENCES)[number]

interface Draft {
  title: string
  text: string
  link: string
  audience: AudienceKind
  categories: CategoryName[]
  members: number[]
  byEmail: boolean
  /** The last day it is shown (`2026-12-31`), or empty. */
  until: string
}

/** The day `days` from today as `<input type="date">` writes it, in the admin's time zone. */
function dayFromNow(days: number): string {
  const day = new Date()
  day.setDate(day.getDate() + days)
  const two = (n: number) => String(n).padStart(2, '0')
  return `${day.getFullYear()}-${two(day.getMonth() + 1)}-${two(day.getDate())}`
}

/** The end of that day, or null without one. */
function endOf(day: string): string | null {
  const end = new Date(`${day}T23:59:59`)
  return Number.isNaN(end.getTime()) ? null : end.toISOString()
}

/** One key per form: pressing Send twice, or again after a lost answer, sends once. */
function newKey(): string {
  // Not `randomUUID`: browsers offer it only over HTTPS.
  return Array.from(crypto.getRandomValues(new Uint8Array(16)), (b) =>
    b.toString(16).padStart(2, '0'),
  ).join('')
}

function audienceOf(draft: Draft): AnnouncementAudience | null {
  switch (draft.audience) {
    case 'everybody':
      return { kind: 'everybody' }
    case 'categories':
      return draft.categories.length > 0
        ? { kind: 'categories', categories: draft.categories }
        : null
    case 'members':
      return draft.members.length > 0 ? { kind: 'members', members: draft.members } : null
  }
}

function isWebAddress(value: string): boolean {
  try {
    const url = new URL(value)
    // An address with a login in it can look like another one; the server refuses it too.
    return /^https?:$/.test(url.protocol) && !url.username && !url.password
  } catch {
    return false
  }
}

type Problems = Partial<Record<'title' | 'text' | 'link' | 'audience' | 'until', true>>

function problemsOf(draft: Draft): Problems {
  const problems: Problems = {}
  if (!draft.title.trim()) problems.title = true
  if (!draft.text.trim()) problems.text = true
  if (draft.link.trim() && !isWebAddress(draft.link.trim())) problems.link = true
  if (!audienceOf(draft)) problems.audience = true
  if (draft.until && (draft.until < dayFromNow(0) || draft.until > dayFromNow(KEPT_DAYS - 1))) {
    problems.until = true
  }
  return problems
}

/**
 * `/admin/people/announcements/new`: write, choose who gets it, see how it looks, send. With
 * `?from=<id>` it starts from an earlier one ("send again as new").
 */
export default function NewAnnouncementPage() {
  const { t } = useTranslation('admin')
  const from = Number(useSearchParams()[0].get('from')) || null
  const announcements = useAnnouncements()
  const categories = useCategories()
  const members = useMembers({ status: 'active' })
  const errorMessage = useApiErrorMessage()

  const queries = [categories, members, ...(from ? [announcements] : [])]
  const failed = queries.find((q) => q.isError)
  // Everybody can be told about these; the private category is never an audience.
  const offered = (categories.data ?? [])
    .filter((c) => c.enabled && c.category !== 'adult')
    .map((c) => c.category)
  const people = (members.data ?? []).map((m) => ({
    value: m.id,
    label: m.displayName,
    meta: m.username,
  }))
  const earlier = from ? announcements.data?.find((a) => a.id === from) : undefined

  return (
    <>
      <PageHeader
        variant="admin"
        title={t('announcements.form.title')}
        description={t('announcements.form.description')}
      />
      {failed ? (
        <QueryError
          message={errorMessage(failed.error)}
          onRetry={() => queries.forEach((q) => void q.refetch())}
        />
      ) : queries.some((q) => q.isPending) ? (
        <Skeleton className="h-96 w-full max-w-2xl rounded-panel" />
      ) : (
        <AnnouncementForm
          key={from}
          start={startFrom(
            earlier,
            offered,
            people.map((p) => p.value),
          )}
          copied={earlier !== undefined}
          offered={offered}
          people={people}
        />
      )}
    </>
  )
}

/** An empty form, or a copy of `earlier` for whoever of its audience is still there. */
function startFrom(
  earlier: Announcement | undefined,
  offered: CategoryName[],
  active: number[],
): Draft {
  const audience = earlier?.audience
  return {
    title: earlier?.title ?? '',
    text: earlier?.text ?? '',
    link: earlier?.link ?? '',
    audience: audience?.kind ?? 'everybody',
    categories:
      audience?.kind === 'categories' ? audience.categories.filter((c) => offered.includes(c)) : [],
    // `members`, not the ids sent to: a new member may have the id of a deleted one.
    members: earlier?.members.map((m) => m.id).filter((m) => active.includes(m)) ?? [],
    byEmail: false,
    until: dayFromNow(SHOWN_DAYS),
  }
}

function AnnouncementForm({
  start,
  copied,
  offered,
  people,
}: {
  start: Draft
  copied: boolean
  offered: CategoryName[]
  people: { value: number; label: string; meta: string }[]
}) {
  const { t } = useTranslation(['admin', 'common'])
  const errorMessage = useApiErrorMessage()
  const send = useSendAnnouncement()
  const [first] = useState(start)
  const [draft, setDraft] = useState(first)
  const [key] = useState(newKey)
  // Problems show after the first press of Send, and go as they are fixed.
  const [pressed, setPressed] = useState(false)
  const form = useRef<HTMLFormElement>(null)
  const id = useId()

  const set = (change: Partial<Draft>) => setDraft((d) => ({ ...d, ...change }))
  const audience = audienceOf(draft)
  const reach = useAnnouncementReach(audience)
  // Never the numbers of the audience chosen before.
  const reached = audience && !reach.isPlaceholderData ? reach.data : undefined
  const emailAvailable = reach.data?.emailAvailable !== false
  const problems = pressed ? problemsOf(draft) : {}
  const dirty = copied || JSON.stringify(draft) !== JSON.stringify(first)

  // Leaving by rendering: the guard is gone before the page changes.
  if (send.isSuccess) return <Navigate to={LIST} replace />

  const submit = (event: FormEvent) => {
    event.preventDefault()
    setPressed(true)
    const found = problemsOf(draft)
    if (!audience || Object.keys(found).length > 0) {
      // After the problems are marked: to the first of them.
      requestAnimationFrame(() =>
        form.current
          ?.querySelector<HTMLElement>('[aria-invalid="true"], [data-invalid] button')
          ?.focus(),
      )
      return
    }
    if (send.isPending) return
    send.mutate(
      {
        key,
        title: draft.title,
        text: draft.text,
        link: draft.link.trim() || null,
        audience,
        byEmail: draft.byEmail && emailAvailable,
        endsAt: endOf(draft.until),
      },
      { onSuccess: (sent) => toast(t('announcements.sent', { count: sent.recipients })) },
    )
  }

  return (
    <div className="grid items-start gap-8 xl:grid-cols-[minmax(0,40rem)_minmax(0,1fr)]">
      <UnsavedChangesGuard when={dirty} />
      <form ref={form} noValidate onSubmit={submit} className="flex min-w-0 flex-col gap-6">
        <FormField
          label={t('announcements.form.titleField')}
          required
          maxLength={TITLE_MAX}
          autoComplete="off"
          value={draft.title}
          error={problems.title && 'required'}
          onChange={(e) => set({ title: e.target.value })}
        />
        <div className="flex flex-col gap-1.5">
          <label htmlFor={`${id}-text`} className="text-sm font-medium text-text-2">
            {t('announcements.form.text')}
            <RequiredMark />
          </label>
          <textarea
            id={`${id}-text`}
            required
            rows={6}
            maxLength={TEXT_MAX}
            value={draft.text}
            aria-invalid={problems.text}
            aria-describedby={`${id}-text-hint`}
            onChange={(e) => set({ text: e.target.value })}
            className={cn(
              'w-full min-w-0 resize-y rounded-control border border-line bg-night-0 px-3 py-2 text-base text-text transition-colors outline-hidden aria-invalid:border-bad',
              'hover:border-text-3 focus-visible:border-polaris focus-visible:outline-2 focus-visible:outline-solid focus-visible:outline-offset-0 focus-visible:outline-polaris/40',
            )}
          />
          <span className="flex items-start justify-between gap-3">
            <span
              id={`${id}-text-hint`}
              className={cn('text-sm', problems.text ? 'text-bad' : 'text-text-3')}
            >
              {problems.text ? t('announcements.form.textMissing') : t('announcements.form.plain')}
            </span>
            <span className="type-data shrink-0 text-xs text-text-3">
              {/* Characters as the server counts them (code points). */}
              {[...draft.text.trim()].length}/{TEXT_MAX}
            </span>
          </span>
        </div>
        <FormField
          label={t('announcements.form.link')}
          type="url"
          inputMode="url"
          autoComplete="off"
          maxLength={LINK_MAX}
          value={draft.link}
          error={problems.link && 'webAddress'}
          onChange={(e) => set({ link: e.target.value })}
        />

        <fieldset
          aria-describedby={problems.audience ? `${id}-audience` : undefined}
          className="flex min-w-0 flex-col items-start gap-3"
        >
          <legend className="mb-1.5 text-sm font-medium text-text-2">
            {t('announcements.form.audience')}
          </legend>
          <Segmented
            label={t('announcements.form.audience')}
            options={AUDIENCES}
            value={draft.audience}
            onChange={(kind) => set({ audience: kind })}
            render={(kind) => t(`announcements.audience.${kind}`)}
          />
          {draft.audience === 'categories' && (
            <div className="flex flex-col gap-2">
              <div className="flex flex-wrap gap-x-6 gap-y-3">
                {offered.map((category) => (
                  <label
                    key={category}
                    className="inline-flex cursor-pointer items-center gap-2 text-base max-lg:min-h-11"
                  >
                    <Checkbox
                      checked={draft.categories.includes(category)}
                      aria-invalid={problems.audience}
                      onCheckedChange={(on) =>
                        set({
                          categories: offered.filter((c) =>
                            c === category ? on === true : draft.categories.includes(c),
                          ),
                        })
                      }
                    />
                    {t(`common:categories.${category}`)}
                  </label>
                ))}
              </div>
              <p className="text-sm text-text-3">{t('announcements.form.categoriesHint')}</p>
            </div>
          )}
          {draft.audience === 'members' && (
            <div className="w-full" data-invalid={problems.audience}>
              <MultiSelect
                label={t('announcements.form.members')}
                options={people}
                value={draft.members}
                onChange={(picked) => set({ members: picked })}
                placeholder={t('announcements.form.membersNone')}
              />
            </div>
          )}
          {problems.audience && (
            <p id={`${id}-audience`} role="alert" className="text-sm text-bad">
              {t('announcements.form.audienceMissing')}
            </p>
          )}
        </fieldset>

        <FormField
          label={t('announcements.form.until')}
          hint={t('announcements.form.untilHint')}
          type="date"
          className="w-48"
          min={dayFromNow(0)}
          max={dayFromNow(KEPT_DAYS - 1)}
          value={draft.until}
          error={problems.until && 'announcementEnd'}
          onChange={(e) => set({ until: e.target.value })}
        />

        <div className="flex items-start gap-4">
          <label htmlFor={`${id}-email`} className="flex min-w-0 flex-1 cursor-pointer flex-col">
            <span className="text-base text-text">{t('announcements.form.email')}</span>
            <span id={`${id}-email-hint`} className="text-sm text-text-3">
              {emailAvailable
                ? t('announcements.form.emailHint')
                : t('announcements.form.emailUnavailable')}
            </span>
          </label>
          <Switch
            id={`${id}-email`}
            aria-describedby={`${id}-email-hint`}
            checked={draft.byEmail && emailAvailable}
            disabled={!emailAvailable}
            onCheckedChange={(on) => set({ byEmail: on })}
          />
        </div>

        {reached?.severalLanguages && (
          <p className="flex items-start gap-2 text-sm text-text-2">
            <InfoIcon aria-hidden className="mt-0.5 size-4 shrink-0 text-text-3" />
            {t('announcements.form.languages')}
          </p>
        )}
        {send.isError && <ErrorNotice>{errorMessage(send.error)}</ErrorNotice>}
        <div className="flex flex-wrap items-center gap-x-4 gap-y-3">
          <ActionButton
            type="submit"
            variant="primary"
            busy={send.isPending}
            doing="sending"
            icon={<SendIcon aria-hidden />}
          >
            {reached
              ? t('announcements.form.sendTo', { count: reached.recipients })
              : t('announcements.form.send')}
          </ActionButton>
          <Button asChild variant="ghost">
            <Link to={LIST}>{t('common:actions.cancel')}</Link>
          </Button>
          {draft.byEmail && emailAvailable && reached && (
            <span role="status" className="text-sm text-text-2">
              {t('announcements.form.byEmailTo', { count: reached.emails })}
            </span>
          )}
        </div>
      </form>

      <section aria-label={t('announcements.form.preview')} className="flex min-w-0 flex-col gap-3">
        <h2 className="type-label text-xs text-text-3">{t('announcements.form.preview')}</h2>
        {/* Looks like the strip; its buttons do nothing here. */}
        <div inert className="safe-none overflow-hidden rounded-card border-line lg:border">
          <AnnouncementStripView title={draft.title.trim() || t('announcements.form.titleField')} />
        </div>
        <div className="flex flex-col gap-3 rounded-panel border border-line bg-night-2 p-6">
          <p className="type-display text-xl font-bold wrap-anywhere text-text">
            {draft.title.trim() || t('announcements.form.titleField')}
          </p>
          <AnnouncementBody
            text={draft.text.trim() || t('announcements.form.text')}
            link={isWebAddress(draft.link.trim()) ? draft.link.trim() : null}
          />
        </div>
      </section>
    </div>
  )
}
