import type { TFunction } from 'i18next'
import { type FormEvent, useId, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'

import { type AudioAnalysis, useAudioAnalysis, useSetAudioAnalysis } from '@/api/audioAnalysis'
import { useApiErrorMessage } from '@/api/errors'
import { timeZone } from '@/api/plays'
import { QueryError } from '@/components/QueryError'
import { Skeleton } from '@/components/Skeleton'
import { StatusChip, type StatusTone } from '@/components/StatusChip'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Switch } from '@/components/ui/switch'
import { formatNumber, formatPercent, formatTime, formatWeekday } from '@/lib/format'

const TONE: Record<AudioAnalysis['state'], StatusTone> = {
  off: 'neutral',
  noServer: 'warn',
  noTracks: 'info',
  running: 'info',
  waiting: 'neutral',
  stuck: 'warn',
  done: 'ok',
}

/** The zone its hours are meant in: once it is on that stays; until then, where the admin is. */
const zoneOf = (analysis: AudioAnalysis) => (analysis.on && analysis.timeZone) || timeZone()

/**
 * The sound analysis of the music server's tracks: what it is for and does, the switch, its hours
 * and how far it is. One switch for the whole instance, below the services because it reads every
 * music server that hands out its files.
 */
export function SoundAnalysis({
  available,
}: {
  /** Whether a music server hands out its files. Without one it is here only to be turned off. */
  available: boolean
}) {
  const { t } = useTranslation('admin')
  const id = useId()
  const analysis = useAudioAnalysis()
  const set = useSetAudioAnalysis()
  const errorMessage = useApiErrorMessage()
  const [typed, setTyped] = useState<Typed>({})
  const data = analysis.data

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

  if (!available && !data?.on) return null
  return (
    <section
      aria-labelledby={`${id}-title`}
      className="mt-8 max-w-3xl rounded-panel border border-line bg-night-1"
    >
      <header className="flex items-start justify-between gap-6 border-b border-line px-5 py-4">
        <div className="min-w-0">
          <div className="flex flex-wrap items-center gap-x-3 gap-y-1.5">
            <h2 id={`${id}-title`} className="type-display text-lg font-bold text-text">
              {t('soundAnalysis.title')}
            </h2>
            {data && (
              <StatusChip
                tone={data.state === 'waiting' && data.problem ? 'warn' : TONE[data.state]}
              >
                {t(`soundAnalysis.state.${data.state}`)}
              </StatusChip>
            )}
          </div>
          <div id={`${id}-about`} className="mt-1.5 flex max-w-prose flex-col gap-1.5 text-sm">
            <p className="text-text-2">{t('soundAnalysis.purpose')}</p>
            <p className="text-text-3">{t('soundAnalysis.how')}</p>
          </div>
        </div>
        {data && (
          <Switch
            className="mt-1"
            checked={data.on}
            aria-busy={set.isPending}
            aria-labelledby={`${id}-title`}
            aria-describedby={`${id}-about`}
            onCheckedChange={(on) =>
              // Turned on with the hours in the fields, saved or not.
              void (on
                ? save(true, typed, t('soundAnalysis.onToast'))
                : save(false, {}, t('soundAnalysis.offToast')))
            }
          />
        )}
      </header>
      <div className="flex flex-col gap-5 px-5 py-5">
        {analysis.isPending && <Skeleton className="h-16 w-full" />}
        {analysis.isError && <QueryError onRetry={() => void analysis.refetch()} />}
        {data && (
          <>
            <Progress analysis={data} />
            <Hours
              analysis={data}
              typed={typed}
              onType={setTyped}
              onSave={() => save(data.on, typed, t('soundAnalysis.hoursToast'))}
            />
          </>
        )}
      </div>
    </section>
  )
}

/** What it does now or waits for, how many tracks are measured, and which are left out. */
function Progress({ analysis }: { analysis: AudioAnalysis }) {
  const { t } = useTranslation('admin')
  const { measured, total, unreadable, tooLong } = analysis.tracks
  const share = total > 0 ? measured / total : 0
  const now = sentence(t, analysis)
  // Off and never used there is nothing to tell. The sentence keeps its place all the same, so that
  // it is read out once there is one.
  const empty = !now && measured === 0
  return (
    <div className={empty ? 'sr-only' : 'flex flex-col gap-2 text-sm'}>
      <p role="status" className={now ? 'text-base text-text' : 'sr-only'}>
        {now}
      </p>
      {total > 0 && !empty && (
        <>
          <span
            role="progressbar"
            aria-label={t('soundAnalysis.title')}
            aria-valuemin={0}
            aria-valuemax={total}
            aria-valuenow={measured}
            aria-valuetext={formatPercent(share)}
            className="h-1.5 overflow-hidden rounded-full bg-line"
          >
            <span
              className="block h-full rounded-full bg-info"
              style={{ width: `${share * 100}%` }}
            />
          </span>
          <p className="type-data text-text-2">
            {t('soundAnalysis.measured', {
              count: total,
              measured: formatNumber(measured),
              total: formatNumber(total),
            })}
          </p>
        </>
      )}
      {unreadable > 0 && (
        <p className="text-text-2">
          {t('soundAnalysis.unreadable', { count: unreadable, number: formatNumber(unreadable) })}
        </p>
      )}
      {tooLong > 0 && (
        <p className="text-text-2">
          {t('soundAnalysis.tooLong', { count: tooLong, number: formatNumber(tooLong) })}
        </p>
      )}
    </div>
  )
}

/** The state in one sentence or two; none while it is off. Times are those of its own zone. */
function sentence(t: TFunction<'admin'>, analysis: AudioAnalysis): string | null {
  const { state, problem, opensAt, closesAt } = analysis
  const until = closesAt ? formatTime(closesAt, zoneOf(analysis)) : ''
  const trouble = problem && t(`soundAnalysis.problem.${problem}`)
  switch (state) {
    case 'off':
      return null
    case 'noServer':
      return t('soundAnalysis.now.noServer')
    case 'noTracks':
      return t('soundAnalysis.now.noTracks')
    case 'running':
      return t('soundAnalysis.now.running', { until })
    case 'waiting': {
      const next =
        opensAt && Date.parse(opensAt) > Date.now()
          ? t('soundAnalysis.now.waiting', {
              from: formatWeekday(opensAt, undefined, zoneOf(analysis)),
            })
          : t('soundAnalysis.now.soon')
      // Why the last hours came to little, also by day.
      return trouble ? `${trouble} ${next}` : next
    }
    case 'stuck':
      return `${trouble ?? ''} ${t('soundAnalysis.now.retry', { until })}`.trim()
    case 'done':
      return t('soundAnalysis.now.done')
  }
}

type Typed = { start?: string; end?: string }

/** When it may run: start and end, saved together once changed. */
function Hours({
  analysis,
  typed,
  onType,
  onSave,
}: {
  analysis: AudioAnalysis
  /** Only what was typed; else the fields show what is saved. */
  typed: Typed
  onType: (typed: Typed) => void
  onSave: () => Promise<boolean>
}) {
  const { t } = useTranslation('admin')
  const id = useId()
  const first = useRef<HTMLInputElement>(null)
  const { start = analysis.start, end = analysis.end } = typed
  const changed = start !== analysis.start || end !== analysis.end
  const same = start === end
  const submit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault()
    if (!changed || same) return
    const byButton = document.activeElement instanceof HTMLButtonElement
    // The button goes once all is saved.
    if ((await onSave()) && byButton) first.current?.focus()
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
        {changed && (
          <Button type="submit" disabled={same}>
            {t('soundAnalysis.saveHours')}
          </Button>
        )}
      </div>
      <p id={`${id}-hint`} className={same ? 'text-sm text-bad' : 'text-sm text-text-3'}>
        {same ? t('soundAnalysis.sameHours') : t('soundAnalysis.zone', { zone: zoneOf(analysis) })}
      </p>
    </form>
  )
}
