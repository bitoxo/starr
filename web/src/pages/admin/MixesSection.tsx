import { PauseIcon, PlayIcon } from 'lucide-react'
import { useRef } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import { toast } from 'sonner'

import { useAttention } from '@/api/attention'
import { useDismissAnalysisHint } from '@/api/audioAnalysis'
import type { CategorySettings } from '@/api/categories'
import { useApiErrorMessage } from '@/api/errors'
import { type Service, useServiceTypes, useServices } from '@/api/services'
import { ActionButton } from '@/components/ActionButton'
import { StatusChip } from '@/components/StatusChip'
import { Button } from '@/components/ui/button'
import { focusElement } from '@/lib/returnFocus'
import { serviceStatus } from '@/lib/services'

import { type Missing, SoundAnalysis } from './SoundAnalysis'
import { PausedLine, usePausePlaylists } from './WritesControl'

/**
 * What an admin sets for mixes: the sound analysis of the library's tracks, and the playlists on
 * the music servers. Whether the category is on changes neither: both go by the servers chosen for
 * music.
 */
export function MixesSection({
  settings,
  onOpenServices,
}: {
  settings: CategorySettings
  /** Follows the link to the category's services, which leaves this section. */
  onOpenServices: () => void
}) {
  const hint = useAttention().data?.soundAnalysisHint
  const services = useServices().data
  const types = useServiceTypes().data
  const withCapability = (capability: string) => {
    const able = types?.filter((type) => type.capabilities.includes(capability)) ?? []
    const connected = (services ?? []).filter((s) => able.some((a) => a.typeId === s.adapterType))
    const chosen = connected.filter((s) => settings.consumers.some((c) => c.serviceId === s.id))
    return { able, connected, chosen }
  }
  const audio = withCapability('audio')
  // Nothing is said to be missing before that is known.
  const missing = (): Missing | null => {
    if (!services || !types) return null
    if (audio.connected.length === 0)
      return { what: 'connect', names: audio.able.map((type) => type.displayName) }
    if (audio.chosen.length === 0)
      return { what: 'choose', names: audio.connected.map((service) => service.name) }
    const unreachable = audio.chosen.filter((s) => serviceStatus(s) === 'unreachable')
    const refused = audio.chosen.filter((s) => serviceStatus(s) === 'error')
    const broken = [...unreachable, ...refused]
    if (broken.length === 0) return null
    return {
      what: refused.length > 0 ? 'refused' : 'unreachable',
      names: broken.map((service) => service.name),
      others: broken.length < audio.chosen.length,
    }
  }
  const keeping = withCapability('playlists')
  // A server that is no longer chosen may still have some.
  const servers = keeping.connected.filter((s) => keeping.chosen.includes(s) || s.writes.playlists)
  const all = useRef<HTMLDivElement>(null)
  return (
    <div ref={all} className="flex flex-col gap-4">
      {hint && (
        <SoundAnalysisHint
          onDismissed={() => {
            const next = all.current?.querySelector<HTMLElement>('h4')
            if (next) focusElement(next, { quiet: true })
          }}
        />
      )}
      <SoundAnalysis missing={missing()} onOpenServices={onOpenServices} />
      {servers.length > 0 && <MixPlaylists servers={servers} />}
    </div>
  )
}

/** An invitation, once per instance: it has no state and no gold, so nothing looks broken. */
function SoundAnalysisHint({ onDismissed }: { onDismissed: () => void }) {
  const { t } = useTranslation('admin')
  const dismiss = useDismissAnalysisHint()
  const errorMessage = useApiErrorMessage()
  return (
    <div
      role="note"
      aria-label={t('soundAnalysis.hint.title')}
      className="flex flex-wrap items-center gap-x-6 gap-y-3 rounded-card border border-dashed border-line px-4 py-3.5"
    >
      <div className="min-w-0 flex-1 basis-80">
        <p className="text-base font-semibold text-text">{t('soundAnalysis.hint.title')}</p>
        <p className="mt-1 max-w-prose text-sm text-text-2">{t('soundAnalysis.hint.text')}</p>
      </div>
      <ActionButton
        size="sm"
        variant="ghost"
        busy={dismiss.isPending}
        onClick={() => {
          // Not `mutate` with callbacks: by then this hint is gone, and they with it.
          void dismiss
            .mutateAsync()
            .then(onDismissed, (error: unknown) => toast.error(errorMessage(error)))
        }}
      >
        {t('soundAnalysis.hint.dismiss')}
      </ActionButton>
    </div>
  )
}

function MixPlaylists({ servers }: { servers: Service[] }) {
  const { t } = useTranslation('admin')
  return (
    <section aria-labelledby="mix-playlists" className="rounded-card border border-line">
      <header className="border-b border-line px-5 py-4">
        <h4 id="mix-playlists" className="text-base font-semibold text-text">
          {t('mixPlaylists.title')}
        </h4>
        <p className="mt-0.5 text-sm text-text-2">{t('mixPlaylists.description')}</p>
      </header>
      <ul className="divide-y divide-line px-5">
        {servers.map((service) => (
          <PlaylistsRow key={service.id} service={service} />
        ))}
      </ul>
    </section>
  )
}

/**
 * The playlists on one server. They are paused here only while its account writes were never live;
 * after that they follow those.
 */
function PlaylistsRow({ service }: { service: Service }) {
  const { t } = useTranslation('admin')
  const { pending, pause } = usePausePlaylists(service)
  const { writes, name } = service
  const { playlists } = writes
  const paused = playlists?.paused ?? false
  const own = writes.state === 'planOnly'
  const state = !playlists ? 'none' : paused ? 'paused' : 'on'
  const label = t(`writes.playlists.${paused ? 'resume' : 'pause'}`)
  return (
    <li className="flex flex-wrap items-center gap-x-6 gap-y-3 py-4">
      <div className="flex min-w-0 flex-1 basis-64 flex-col items-start gap-1">
        <div className="flex max-w-full flex-wrap items-center gap-x-3 gap-y-1">
          <h5 className="font-semibold break-words text-text">{name}</h5>
          <StatusChip tone={{ none: 'neutral', on: 'ok', paused: 'warn' }[state] as 'ok'}>
            {t(`mixPlaylists.state.${state}`)}
          </StatusChip>
        </div>
        {!playlists && <p className="text-sm text-text-2">{t('mixPlaylists.none')}</p>}
        {playlists && playlists.waiting > 0 && (
          <p className="text-sm text-text-2">
            {t('writes.playlists.waiting', { count: playlists.waiting })}
          </p>
        )}
        {playlists && !own && (
          <p className="text-sm text-text-2">
            {t(`mixPlaylists.${paused ? 'followsPaused' : 'followsLive'}`)}
          </p>
        )}
        {playlists && <PausedLine writes={writes} />}
      </div>
      {playlists &&
        (own ? (
          <ActionButton
            variant="secondary"
            aria-label={`${label}: ${name}`}
            busy={pending}
            onClick={() => pause(!paused)}
            icon={paused ? <PlayIcon aria-hidden /> : <PauseIcon aria-hidden />}
          >
            {label}
          </ActionButton>
        ) : (
          <Button asChild variant="secondary">
            <Link to={`/admin/media/accounts?service=${service.id}`}>
              {t('mixPlaylists.openAccounts')}
            </Link>
          </Button>
        ))}
    </li>
  )
}
