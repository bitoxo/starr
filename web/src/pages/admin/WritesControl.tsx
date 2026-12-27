import { HourglassIcon } from 'lucide-react'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import { toast } from 'sonner'

import { useApiErrorMessage } from '@/api/errors'
import {
  type HeldAcquisitions,
  type Service,
  useFetchHeld,
  useSetWritesPaused,
} from '@/api/services'
import { Button } from '@/components/ui/button'
import { ActionButton } from '@/components/ActionButton'
import { StatusChip } from '@/components/StatusChip'
import {
  Dialog,
  DialogBody,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'
import { Switch } from '@/components/ui/switch'
import { formatDateTime, formatRelative } from '@/lib/format'
import { cn } from '@/lib/utils'
import { type ServiceWrites, WRITES_TONE, heldLabel, waitingLink } from '@/lib/writes'

type WritesService = Pick<Service, 'id' | 'name' | 'writes'>

/**
 * The writes of one service, the same on every admin page: Plan only · On · Paused · Waits for you
 * (n), who paused them, and the way to change them. Sources are paused and resumed with the switch
 * (resuming names what goes out first); account writes are only ever confirmed with the plan in
 * view, so the control leads to the plan instead. Where they were never live, the playlists of mixes
 * and Audiobookshelf's podcasts are paused on their own, on a line of their own. `row` fits a
 * table cell or a role row; `full` heads a panel. Pages that bring their own action (the Inbox, the
 * account plan) pass `action={false}`.
 */
export function WritesControl({
  service,
  variant = 'row',
  action = true,
  waitingLink: linkWaiting = true,
}: {
  service: WritesService
  variant?: 'row' | 'full'
  action?: boolean
  /** "Waits for you" leads to the Inbox item (off on the Inbox itself). */
  waitingLink?: boolean
}) {
  const { t } = useTranslation('admin')
  const { writes } = service
  if (writes.kind === 'none' || !writes.state) {
    return <span className="text-sm text-text-3">{t('writes.readOnly')}</span>
  }
  const waiting = writes.waiting
  const reason = waiting ? waitingReason(waiting, t) : undefined
  const waitingChip = waiting && (
    <StatusChip tone="warn" icon={HourglassIcon}>
      {t('writes.waiting', { count: waiting.count })}
    </StatusChip>
  )
  return (
    <div className={cn('flex min-w-0 flex-col gap-1', variant === 'full' && 'gap-1.5')}>
      <div className="flex flex-wrap items-center gap-2">
        {action && writes.kind === 'source' && <SourceSwitch service={service} />}
        {variant === 'full' && (
          <span className="text-sm font-semibold text-text">{t('writes.title')}</span>
        )}
        <StatusChip tone={WRITES_TONE[writes.state]}>
          {t(`writes.state.${writes.state}`)}
        </StatusChip>
        {waitingChip &&
          (linkWaiting ? (
            <Link
              to={waitingLink(service.id, writes)}
              aria-label={`${t('writes.waiting', { count: waiting.count })}: ${reason}`}
              title={reason}
              className="rounded-full transition-[filter] hover:brightness-125"
            >
              {waitingChip}
            </Link>
          ) : (
            waitingChip
          ))}
        {action && writes.kind === 'accounts' && (
          <Link
            to={`/admin/media/accounts?service=${service.id}`}
            aria-label={t('writes.openPlanFor', { name: service.name })}
            className="rounded-control text-sm text-text-2 underline decoration-line underline-offset-2 transition-colors hover:text-text"
          >
            {t('writes.openPlan')}
          </Link>
        )}
      </div>
      {writes.playlists && writes.state === 'planOnly' && (
        <div className="flex flex-wrap items-center gap-2">
          {action && <PlaylistsSwitch service={service} />}
          <span className="text-sm text-text-2">{t('writes.playlists.title')}</span>
          <StatusChip tone={WRITES_TONE[writes.playlists.paused ? 'paused' : 'live']}>
            {t(`writes.state.${writes.playlists.paused ? 'paused' : 'live'}`)}
          </StatusChip>
        </div>
      )}
      {writes.podcasts && writes.state === 'planOnly' && (
        <div className="flex flex-wrap items-center gap-2">
          {action && <PodcastsSwitch service={service} />}
          <span className="text-sm text-text-2">{t('writes.podcasts.title')}</span>
          <StatusChip tone={WRITES_TONE[writes.podcasts.paused ? 'paused' : 'live']}>
            {t(`writes.state.${writes.podcasts.paused ? 'paused' : 'live'}`)}
          </StatusChip>
        </div>
      )}
      {writes.playlists != null && writes.playlists.waiting > 0 && (
        <span className="text-xs text-text-2">
          {t('writes.playlists.waiting', { count: writes.playlists.waiting })}
        </span>
      )}
      <PausedLine writes={writes} />
    </div>
  )
}

/** Who paused the writes and when; nothing while they go out. */
export function PausedLine({ writes }: { writes: ServiceWrites }) {
  const { t } = useTranslation('admin')
  if (!writes.pausedAt) return null
  const when = formatRelative(writes.pausedAt)
  const line = writes.automatic
    ? t('writes.pausedAuto', { when })
    : t('writes.pausedBy', { name: writes.pausedBy ?? '–', when })
  return (
    <span className="text-xs text-text-3" title={`${line} · ${formatDateTime(writes.pausedAt)}`}>
      {line}
    </span>
  )
}

/** Pauses or resumes the playlists of mixes on a service, and says so. */
export function usePausePlaylists({ id, name }: Pick<Service, 'id' | 'name'>) {
  const { t } = useTranslation('admin')
  const errorMessage = useApiErrorMessage()
  const setPaused = useSetWritesPaused()
  return {
    pending: setPaused.isPending,
    pause: (paused: boolean) =>
      setPaused.mutate(
        { id, paused },
        {
          onSuccess: () =>
            toast(t(`writes.playlists.${paused ? 'pausedToast' : 'resumedToast'}`, { name })),
          onError: (error) => toast.error(errorMessage(error)),
        },
      ),
  }
}

function PlaylistsSwitch({ service }: { service: WritesService }) {
  const { t } = useTranslation('admin')
  const { pending, pause } = usePausePlaylists(service)
  return (
    <Switch
      checked={!service.writes.playlists?.paused}
      busy={pending}
      aria-label={t('writes.playlists.label', { name: service.name })}
      onCheckedChange={(on) => pause(!on)}
    />
  )
}

/** The toasts of pausing and resuming Audiobookshelf's podcasts on their own. */
const PODCAST_TOASTS = {
  paused: 'writes.podcasts.pausedToast',
  resumed: 'writes.podcasts.resumedToast',
} as const

/** What pausing and resuming say, as translation keys. */
type PauseToasts = {
  paused: 'writes.pausedToast' | 'writes.podcasts.pausedToast'
  resumed: 'writes.resumedToast' | 'writes.podcasts.resumedToast'
}

/**
 * Pauses or resumes writes that send approved requests out: a source's, or Audiobookshelf's podcasts
 * while its account writes were never live. Resuming names what goes out first: render `dialog`.
 */
function useSourcePause(service: Pick<Service, 'id' | 'name'>, toasts: PauseToasts) {
  const { t } = useTranslation('admin')
  const errorMessage = useApiErrorMessage()
  const setPaused = useSetWritesPaused()
  const fetchHeld = useFetchHeld()
  const [checking, setChecking] = useState(false)
  // Held titles waiting for the admin's confirmation before resuming.
  const [confirm, setConfirm] = useState<HeldAcquisitions | null>(null)

  const apply = async (on: boolean) => {
    try {
      await setPaused.mutateAsync({ id: service.id, paused: !on })
      setConfirm(null)
      toast(t(on ? toasts.resumed : toasts.paused, { name: service.name }))
    } catch (err) {
      toast.error(errorMessage(err))
    }
  }

  const set = async (on: boolean) => {
    if (!on) return apply(false)
    // Only ask when resuming sends something out.
    setChecking(true)
    try {
      const held = await fetchHeld(service.id)
      if (held.total > 0 || held.stopTotal > 0) setConfirm(held)
      else await apply(true)
    } catch (err) {
      toast.error(errorMessage(err))
    } finally {
      setChecking(false)
    }
  }

  return {
    pending: setPaused.isPending || checking,
    /** On (resume, after naming what goes out) or off (pause). */
    set,
    dialog: (
      <ResumeWritesDialog
        name={service.name}
        held={confirm}
        pending={setPaused.isPending}
        onConfirm={() => apply(true)}
        onCancel={() => setConfirm(null)}
      />
    ),
  }
}

/**
 * Writes to a source on or paused. While paused, approved requests wait as held; resuming sends
 * them out, after naming them.
 */
function SourceSwitch({ service }: { service: WritesService }) {
  const { t } = useTranslation('admin')
  const pause = useSourcePause(service, {
    paused: 'writes.pausedToast',
    resumed: 'writes.resumedToast',
  })
  return (
    <>
      <Switch
        checked={service.writes.state !== 'paused'}
        busy={pause.pending}
        aria-label={t('writes.label', { name: service.name })}
        onCheckedChange={pause.set}
      />
      {pause.dialog}
    </>
  )
}

/** Pauses or resumes Audiobookshelf's podcasts while its account writes were never live. */
export function usePausePodcasts(service: Pick<Service, 'id' | 'name'>) {
  return useSourcePause(service, PODCAST_TOASTS)
}

/** Audiobookshelf's podcasts on or paused while its account writes were never live. */
function PodcastsSwitch({ service }: { service: WritesService }) {
  const { t } = useTranslation('admin')
  const pause = usePausePodcasts(service)
  return (
    <>
      <Switch
        checked={!service.writes.podcasts?.paused}
        busy={pause.pending}
        aria-label={t('writes.podcasts.label', { name: service.name })}
        onCheckedChange={pause.set}
      />
      {pause.dialog}
    </>
  )
}

/**
 * Confirms resuming writes when approved titles or stops are held (a stop turns off the monitoring
 * Starr switched on for a title nobody wants any more).
 */
export function ResumeWritesDialog({
  name,
  held,
  pending,
  onConfirm,
  onCancel,
}: {
  /** The source's name. */
  name: string
  held: HeldAcquisitions | null
  pending: boolean
  onConfirm: () => void
  onCancel: () => void
}) {
  const { t } = useTranslation('admin')
  const more = held ? held.total - held.preview.length : 0
  const moreStops = held ? held.stopTotal - held.stops.length : 0
  return (
    <Dialog open={held !== null} onOpenChange={(open) => !open && !pending && onCancel()}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>{t('writes.confirmTitle', { name })}</DialogTitle>
          <DialogDescription>
            {held && held.total > 0
              ? t('writes.confirmDescription', { count: held.total, name })
              : t('writes.confirmStopsOnly', { name })}
          </DialogDescription>
        </DialogHeader>
        <DialogBody>
          {held && held.total > 0 && (
            <ul className="flex flex-col gap-1.5 rounded-card border border-line bg-night-0 px-4 py-3 text-base text-text">
              {held.preview.map((title) => (
                <li key={`${title.title}-${title.year}-${title.season}`} className="truncate">
                  {heldLabel(title)}
                </li>
              ))}
              {more > 0 && (
                <li className="text-text-3">{t('writes.confirmMore', { count: more })}</li>
              )}
            </ul>
          )}
          {held && held.stopTotal > 0 && (
            <div className="flex flex-col gap-2">
              <p className="text-sm text-text-2">
                {t('writes.confirmStops', { count: held.stopTotal, name })}
              </p>
              <ul className="flex flex-col gap-1.5 rounded-card border border-line bg-night-0 px-4 py-3 text-base text-text">
                {held.stops.map((title) => (
                  <li
                    key={`stop-${title.title}-${title.year}-${title.season}`}
                    className="flex items-baseline gap-2 truncate"
                  >
                    <span className="type-label shrink-0 text-xs text-text-3">
                      {t('writes.stopLine')}
                    </span>
                    <span className="truncate">{heldLabel(title)}</span>
                  </li>
                ))}
                {moreStops > 0 && (
                  <li className="text-text-3">{t('writes.confirmMore', { count: moreStops })}</li>
                )}
              </ul>
            </div>
          )}
        </DialogBody>
        <DialogFooter>
          <Button variant="ghost" disabled={pending} onClick={onCancel}>
            {t('writes.confirmCancel')}
          </Button>
          <ActionButton variant="primary" busy={pending} onClick={onConfirm}>
            {t('writes.confirmResume')}
          </ActionButton>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

/** Why something waits, in words; a held plan names failed writes beside it. */
function waitingReason(
  waiting: NonNullable<ServiceWrites['waiting']>,
  t: ReturnType<typeof useTranslation<'admin'>>['t'],
): string {
  switch (waiting.reason) {
    case 'held':
      return t('writes.reason.held', { count: waiting.count })
    case 'planHeld':
      return waiting.count > 1 ? t('writes.reason.planHeldAndFailed') : t('writes.reason.planHeld')
    case 'writeFailed':
      return t('writes.reason.writeFailed', { count: waiting.count })
  }
}
