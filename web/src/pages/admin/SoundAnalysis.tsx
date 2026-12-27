import type { TFunction } from 'i18next'
import { TriangleAlertIcon } from 'lucide-react'
import { type FormEvent, type ReactNode, useEffect, useId, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import { toast } from 'sonner'

import { type AudioAnalysis, useAudioAnalysis, useSetAudioAnalysis } from '@/api/audioAnalysis'
import { useApiErrorMessage } from '@/api/errors'
import { timeZone } from '@/api/plays'
import { ActionButton } from '@/components/ActionButton'
import { Disclosure } from '@/components/Disclosure'
import { ProgressFill } from '@/components/ProgressFill'
import { QueryError } from '@/components/QueryError'
import { Skeleton } from '@/components/Skeleton'
import { StatusChip, type StatusTone } from '@/components/StatusChip'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Switch } from '@/components/ui/switch'
import {
  formatAndList,
  formatHours,
  formatNumber,
  formatOrList,
  formatPercent,
  formatTime,
  formatWeekday,
} from '@/lib/format'
import { cn } from '@/lib/utils'

import { AdminDocsLink } from './AdminDocsLink'

/** What keeps the tracks from being measured, as the services tell, and which it is about. */
export type Missing =
  | { what: 'connect' | 'choose'; names: string[] }
  | {
      what: 'unreachable' | 'refused'
      names: string[]
      /** Whether other servers work, whose tracks are measured meanwhile. */
      others: boolean
    }

const SERVICES = '/admin/media/services'
const LINK =
  'relative rounded-control text-text-2 underline decoration-line underline-offset-2 transition-colors hover:text-text max-lg:after:absolute max-lg:after:-inset-x-1 max-lg:after:-inset-y-3'

/** The states that are worth a chip; off, waiting and a missing server are said otherwise. */
const CHIP: Partial<Record<AudioAnalysis['state'], StatusTone>> = {
  noTracks: 'info',
  running: 'info',
  stuck: 'warn',
  done: 'ok',
}

/** The zone its hours are meant in: once it is on that stays; until then, where the admin is. */
const zoneOf = (analysis: AudioAnalysis) => (analysis.on && analysis.timeZone) || timeZone()

/** Whether the clocks there show what they show here; then its zone needs no name. */
const sameClock = (zone: string) => {
  const now = new Date().toISOString()
  return formatWeekday(now, undefined, zone) === formatWeekday(now)
}

/**
 * The sound analysis of the music servers' tracks: what it is for, the switch, how far it is and
 * how long it still takes. What is rarely needed (its hours, why tracks are left out) opens on
 * demand. One switch for the whole instance.
 */
export function SoundAnalysis({
  missing,
  onOpenServices,
}: {
  missing: Missing | null
  onOpenServices: () => void
}) {
  const { t } = useTranslation('admin')
  const id = useId()
  const analysis = useAudioAnalysis()
  const set = useSetAudioAnalysis()
  const errorMessage = useApiErrorMessage()
  const [typed, setTyped] = useState<Typed>({})
  // Which of the two is being saved: only the control that was pressed shows it.
  const [saving, setSaving] = useState<'switch' | 'hours' | null>(null)
  const data = analysis.data
  // Without a server it can only be turned off.
  const impossible = missing?.what === 'connect' || missing?.what === 'choose'

  // Resolves to whether it was saved. One change at a time: the controls stay focusable meanwhile,
  // so nobody loses their place.
  const save = async (on: boolean, hours: Typed, done: string): Promise<boolean> => {
    if (!data || set.isPending) return false
    const { start = data.start, end = data.end } = hours
    if (!start || !end || start === end) {
      toast.error(t('soundAnalysis.sameHours'))
      return false
    }
    try {
      await set.mutateAsync({ on, start, end, timeZone: zoneOf(data) })
      if (hours === typed) setTyped({})
      toast(done)
      return true
    } catch (error) {
      toast.error(errorMessage(error))
      return false
    }
  }

  const tone = data && CHIP[data.state]
  return (
    <section
      aria-labelledby={`${id}-title`}
      className="rounded-panel border border-line bg-night-1"
    >
      <header className="flex items-start justify-between gap-6 border-b border-line px-5 py-4">
        <div className="min-w-0">
          <div className="flex flex-wrap items-center gap-x-3 gap-y-1.5">
            <h2 id={`${id}-title`} className="type-display text-lg font-bold text-text">
              {t('soundAnalysis.title')}
            </h2>
            {tone && (
              <StatusChip tone={tone}>
                {t(`soundAnalysis.state.${data.state as 'running'}`)}
              </StatusChip>
            )}
          </div>
          <div id={`${id}-about`} className="mt-0.5 flex max-w-prose flex-col gap-1.5 text-sm">
            <p className="text-text-2">{t('soundAnalysis.purpose')}</p>
            {data && !data.on && <p className="text-text-3">{t('soundAnalysis.how')}</p>}
          </div>
          <AdminDocsLink topic="soundAnalysis" className="mt-1.5" />
        </div>
        {data && (
          <Switch
            className={cn('mt-1', !data.on && impossible && 'cursor-not-allowed opacity-50')}
            checked={data.on}
            // Not `disabled`, which would take the focus from it when it is turned off.
            aria-disabled={(!data.on && impossible) || undefined}
            busy={set.isPending && saving === 'switch'}
            blocked={set.isPending}
            aria-labelledby={`${id}-title`}
            aria-describedby={`${id}-about${missing ? ` ${id}-missing` : ''}`}
            onCheckedChange={(on) => {
              if (on && impossible) return
              setSaving('switch')
              // Turned on with the hours in the fields, saved or not.
              void (on
                ? save(true, typed, t('soundAnalysis.onToast'))
                : save(false, {}, t('soundAnalysis.offToast')))
            }}
          />
        )}
      </header>
      <div className="flex flex-col gap-4 px-5 py-5 text-sm">
        {missing && (
          <MissingNote id={`${id}-missing`} missing={missing} onOpenServices={onOpenServices} />
        )}
        {analysis.isPending && <Skeleton className="h-16 w-full" />}
        {analysis.isError && <QueryError onRetry={() => void analysis.refetch()} />}
        {data && (
          <>
            <Progress analysis={data} missing={missing !== null} />
            <Hours
              analysis={data}
              typed={typed}
              onType={setTyped}
              saving={set.isPending && saving === 'hours'}
              onSave={() => {
                setSaving('hours')
                return save(data.on, typed, t('soundAnalysis.hoursToast'))
              }}
            />
            <LeftOut tracks={data.tracks} />
          </>
        )}
      </div>
    </section>
  )
}

function Warning({ id, children }: { id?: string; children: ReactNode }) {
  return (
    <p id={id} className="flex max-w-prose items-start gap-2 text-text">
      <TriangleAlertIcon aria-hidden className="mt-0.5 size-4 shrink-0 text-warn" />
      <span>{children}</span>
    </p>
  )
}

/** What is missing and the way to where it is solved. */
function MissingNote({
  id,
  missing,
  onOpenServices,
}: {
  id: string
  missing: Missing
  onOpenServices: () => void
}) {
  const { t } = useTranslation('admin')
  const { what, names } = missing
  const say = (): string => {
    if ('others' in missing) {
      const who = { count: names.length, names: formatAndList(names) }
      const effect = t(`soundAnalysis.missing.${missing.others ? 'some' : 'all'}`)
      return `${t(`soundAnalysis.missing.${missing.what}`, who)} ${effect}`
    }
    return missing.what === 'connect'
      ? t('soundAnalysis.missing.connect', { types: formatOrList(names) })
      : t('soundAnalysis.missing.choose', { names: formatOrList(names) })
  }
  return (
    <Warning id={id}>
      {say()}{' '}
      {what === 'choose' ? (
        <Link
          to="/admin/media/categories/music?section=services"
          className={LINK}
          onClick={onOpenServices}
        >
          {t('soundAnalysis.missing.openChoice')}
        </Link>
      ) : (
        <Link to={SERVICES} className={LINK}>
          {t('soundAnalysis.missing.openServices')}
        </Link>
      )}
    </Warning>
  )
}

/** How many tracks are measured and how long the rest takes; what it does now if that is news. */
function Progress({ analysis, missing }: { analysis: AudioAnalysis; missing: boolean }) {
  const { t } = useTranslation('admin')
  const { measured, total } = analysis.tracks
  const share = total > 0 ? measured / total : 0
  const { text, trouble } = sentence(t, analysis, missing)
  // With a server missing nobody knows.
  const remaining = missing ? null : remainingTime(t, analysis)
  const count = t('soundAnalysis.measured', {
    count: total,
    measured: formatNumber(measured),
    total: formatNumber(total),
  })
  return (
    <>
      {total > 0 && (analysis.on || measured > 0) && (
        <div className="flex flex-col gap-2">
          <span
            role="progressbar"
            aria-label={t('soundAnalysis.title')}
            aria-valuemin={0}
            aria-valuemax={total}
            aria-valuenow={measured}
            aria-valuetext={formatPercent(share)}
            className="h-1.5 max-w-prose overflow-hidden rounded-full bg-line"
          >
            <ProgressFill value={share} />
          </span>
          <p className="type-data text-base text-text">
            {remaining ? `${count} · ${remaining}` : count}
          </p>
        </div>
      )}
      {/* Keeps its place while there is nothing to say, so that it is read out once there is. */}
      <div role="status" className={text ? undefined : 'sr-only'}>
        {trouble ? (
          <Warning>
            {text}
            {(analysis.problem === 'server' || analysis.problem === 'login') && (
              <>
                {' '}
                <Link to={SERVICES} className={LINK}>
                  {t('soundAnalysis.missing.openServices')}
                </Link>
              </>
            )}
          </Warning>
        ) : (
          <p className="text-text-2">{text}</p>
        )}
      </div>
    </>
  )
}

/** "about 3 more nights", that this is not known yet, or nothing while it does not go on. */
function remainingTime(t: TFunction<'admin'>, analysis: AudioAnalysis): string | null {
  const { state, problem, nightsLeft, tracks } = analysis
  if (problem || (state !== 'running' && state !== 'waiting')) return null
  const night = atNight(analysis)
  if (nightsLeft == null && tracks.measured > 0) return t('soundAnalysis.unknown')
  if (nightsLeft == null) return t(`soundAnalysis.${night ? 'nightsLater' : 'daysLater'}`)
  return t(`soundAnalysis.${night ? 'nights' : 'days'}`, { count: nightsLeft })
}

/** Whether its hours are what people call a night: from the evening or after midnight to the morning. */
function atNight({ start, end }: { start: string; end: string }): boolean {
  const [from, to] = [start, end].map(
    (clock) => Number(clock.slice(0, 2)) * 60 + Number(clock.slice(3)),
  )
  const length = (to - from + 24 * 60) % (24 * 60)
  return length <= 12 * 60 && to <= 10 * 60 && (to < from || from < 6 * 60)
}

/**
 * What it does now or what keeps it from going on; nothing while it is off or only waits for its
 * hours, which are told anyway. Times are those of its own zone. `missing` says about the server
 * what could be said here.
 */
function sentence(
  t: TFunction<'admin'>,
  analysis: AudioAnalysis,
  missing: boolean,
): { text: string | null; trouble?: boolean } {
  const { state, problem, opensAt, closesAt } = analysis
  const until = closesAt ? formatTime(closesAt, zoneOf(analysis)) : ''
  const known = missing && (problem === 'server' || problem === 'login')
  const trouble = problem && !known ? t(`soundAnalysis.problem.${problem}`) : null
  const later = opensAt != null && Date.parse(opensAt) > Date.now()
  switch (state) {
    case 'off':
    case 'noServer':
      return { text: null }
    case 'noTracks':
      return { text: t('soundAnalysis.now.noTracks') }
    case 'running':
      return { text: t('soundAnalysis.now.running', { until }) }
    case 'waiting': {
      if (!later) return { text: t('soundAnalysis.now.soon') }
      // Why the last hours came to little, also by day.
      if (!trouble) return { text: null }
      const from = formatWeekday(opensAt, undefined, zoneOf(analysis))
      return { text: `${trouble} ${t('soundAnalysis.now.next', { from })}`, trouble: true }
    }
    case 'stuck': {
      const retry = t('soundAnalysis.now.retry', { until })
      return trouble ? { text: `${trouble} ${retry}`, trouble: true } : { text: retry }
    }
    case 'done':
      return { text: t('soundAnalysis.now.done') }
  }
}

/** The tracks that will not be measured, in one short line; why, on demand. */
function LeftOut({ tracks: { unreadable, tooLong } }: { tracks: AudioAnalysis['tracks'] }) {
  const { t } = useTranslation('admin')
  const id = useId()
  const [open, setOpen] = useState(false)
  const count = unreadable + tooLong
  if (count === 0) return null
  return (
    <div className="text-text-2">
      <p>
        {t('soundAnalysis.leftOut', { count, number: formatNumber(count) })} ·{' '}
        <button
          type="button"
          aria-expanded={open}
          aria-controls={open ? id : undefined}
          className={`${LINK} cursor-pointer`}
          onClick={() => setOpen(!open)}
        >
          {t('soundAnalysis.details')}
        </button>
      </p>
      <Disclosure open={open}>
        <div id={id} className="flex flex-col gap-1 pt-1.5 text-text-3">
          {unreadable > 0 && (
            <p>
              {t('soundAnalysis.unreadable', {
                count: unreadable,
                number: formatNumber(unreadable),
              })}
            </p>
          )}
          {tooLong > 0 && (
            <p>{t('soundAnalysis.tooLong', { count: tooLong, number: formatNumber(tooLong) })}</p>
          )}
        </div>
      </Disclosure>
    </div>
  )
}

type Typed = { start?: string; end?: string }

/** When it may run, as a sentence; "Change" opens start and end, which are saved together. */
function Hours({
  analysis,
  typed,
  onType,
  saving,
  onSave,
}: {
  analysis: AudioAnalysis
  /** Only what was typed; else the fields show what is saved. */
  typed: Typed
  onType: (typed: Typed) => void
  saving: boolean
  onSave: () => Promise<boolean>
}) {
  const { t } = useTranslation('admin')
  const id = useId()
  const [editing, setEditing] = useState(false)
  const first = useRef<HTMLInputElement>(null)
  const change = useRef<HTMLButtonElement>(null)
  // The sentence and the form take each other's place: focus follows.
  const refocus = useRef(false)
  useEffect(() => {
    if (!refocus.current) return
    refocus.current = false
    ;(editing ? first : change).current?.focus()
  }, [editing])
  const edit = (next: boolean) => {
    refocus.current = true
    setEditing(next)
  }
  const { start = analysis.start, end = analysis.end } = typed
  const same = start === end
  const zone = zoneOf(analysis)

  if (!editing) {
    const [from, to] = formatHours(analysis.start, analysis.end)
    const hours = t(`soundAnalysis.${atNight(analysis) ? 'everyNight' : 'everyDay'}`, { from, to })
    return (
      <p className="text-text-2">
        {sameClock(zone) ? hours : `${hours} (${zone})`} ·{' '}
        <button
          ref={change}
          type="button"
          aria-label={t('soundAnalysis.changeLabel')}
          className={`${LINK} cursor-pointer`}
          onClick={() => edit(true)}
        >
          {t('soundAnalysis.change')}
        </button>
      </p>
    )
  }

  const submit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault()
    if (same) return
    const changed = start !== analysis.start || end !== analysis.end
    if (!changed || (await onSave())) edit(false)
  }
  const field = (name: 'from' | 'to', value: string, onChange: (value: string) => void) => (
    <div className="flex flex-col gap-1.5">
      <Label htmlFor={`${id}-${name}`}>{t(`soundAnalysis.${name}`)}</Label>
      <Input
        ref={name === 'from' ? first : undefined}
        id={`${id}-${name}`}
        type="time"
        required
        value={value}
        aria-invalid={same || undefined}
        aria-describedby={`${id}-hint`}
        className="w-36"
        onChange={(event) => onChange(event.target.value)}
      />
    </div>
  )
  return (
    <form onSubmit={(event) => void submit(event)} className="flex flex-col gap-2">
      <div className="flex flex-wrap items-end gap-3">
        {field('from', start, (start) => onType({ ...typed, start }))}
        {field('to', end, (end) => onType({ ...typed, end }))}
        <ActionButton type="submit" busy={saving} doing="saving" disabled={same}>
          {t('soundAnalysis.saveHours')}
        </ActionButton>
        <Button
          type="button"
          variant="ghost"
          onClick={() => {
            onType({})
            edit(false)
          }}
        >
          {t('soundAnalysis.cancel')}
        </Button>
      </div>
      <p id={`${id}-hint`} className={same ? 'text-bad' : 'text-text-3'}>
        {same ? t('soundAnalysis.sameHours') : t('soundAnalysis.zone', { zone })}
      </p>
    </form>
  )
}
