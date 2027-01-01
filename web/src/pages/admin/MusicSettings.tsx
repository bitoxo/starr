import { ChevronDownIcon } from 'lucide-react'
import { type ReactNode, useId, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, Navigate, useLocation } from 'react-router'
import { z } from 'zod'

import { useAcquisitionServices } from '@/api/acquisitionServices'
import { useAttention } from '@/api/attention'
import type { CategorySettings } from '@/api/categories'
import { useLeavingLidarr } from '@/api/leavingLidarr'
import { type Service, useServices } from '@/api/services'
import { Disclosure } from '@/components/Disclosure'
import { StatusChip } from '@/components/StatusChip'
import { Button } from '@/components/ui/button'
import { MUSIC_SERVER, onWishlist, OWN_SERVICES, serviceStatus, SORTER } from '@/lib/services'
import { useUrlState } from '@/lib/urlState'
import { useNow } from '@/lib/useNow'
import { cn } from '@/lib/utils'

import { CategoryQuotaForm } from './CategoryForms'
import {
  CategorySwitch,
  defaultCatalogOf,
  FollowCapSettings,
  RelevanceSettings,
  SourceSettings,
} from './CategoryParts'
import { RolesEditor, SourceEditor } from './CategoryRoles'
import { LeavingLidarr, useLeaving } from './LeavingLidarr'
import { MixesSection } from './MixesSection'
import { MoveOpenAlbums } from './MoveOpenAlbums'
import { MusicQuality } from './MusicQuality'

const SECTIONS = ['services', 'discover', 'quota', 'follows', 'mixes'] as const
type Section = (typeof SECTIONS)[number]

/**
 * The settings of music: who may, who brings the albums, in which quality. Then what runs, and
 * everything else folded up, one at a time and in the address (`?section=`).
 */
export function MusicSettings({ settings }: { settings: CategorySettings }) {
  const { t } = useTranslation('admin')
  const wishlist = onWishlist(settings)
  // On the way out of Lidarr the open albums have their place in that card while it is their turn.
  const movedAbove = useLeaving()?.next.step.step === 'open_albums'
  const placeKnown = !useLeavingLidarr().isPending
  const { hash } = useLocation()
  // These blocks used to be here: an old link still finds them.
  const moved = [OWN_SERVICES, SORTER].find((place) => place.hash === hash)
  if (moved) return <Navigate to={moved} replace />
  return (
    <div className="flex flex-col gap-6">
      <LeavingLidarr />
      <div className="divide-y divide-line rounded-panel border border-line bg-night-1">
        <Question title={t('musicSettings.who.title')} hint={t('musicSettings.who.hint')}>
          <CategorySwitch settings={settings} />
        </Question>
        <Question title={t('musicSettings.source.title')} hint={t('musicSettings.source.hint')}>
          <SourceEditor settings={settings} />
          {settings.source && !wishlist && (
            <p className="text-sm text-text-3">{t('categories.musicAvailability')}</p>
          )}
          {placeKnown && !movedAbove && <MoveOpenAlbums />}
        </Question>
        <Question title={t('musicSettings.quality.title')} hint={t('musicSettings.quality.hint')}>
          {wishlist ? (
            <MusicQuality />
          ) : settings.source ? (
            <SourceSettings settings={settings} />
          ) : (
            <p className="text-sm text-text-2">{t('musicSettings.quality.later')}</p>
          )}
        </Question>
      </div>
      {settings.source && <WhatRuns settings={settings} wishlist={wishlist} />}
      <MoreSettings settings={settings} />
    </div>
  )
}

function Question({ title, hint, children }: { title: string; hint: string; children: ReactNode }) {
  const id = useId()
  return (
    <section
      aria-labelledby={id}
      className="grid gap-x-6 gap-y-3 px-5 py-5 lg:grid-cols-[15rem_minmax(0,1fr)]"
    >
      <div>
        <h2 id={id} className="type-display text-lg font-bold text-text">
          {title}
        </h2>
        <p className="mt-0.5 text-sm text-text-2">{hint}</p>
      </div>
      <div className="flex min-w-0 flex-col gap-3">{children}</div>
    </section>
  )
}

/** How something is that music needs, the most urgent first. */
const HOW = ['attention', 'unreachable', 'paused', 'silent', 'new', 'unknown', 'running'] as const
type How = (typeof HOW)[number]

function howIs(service: Service, now: Date): How {
  if (service.writes.kind === 'source' && service.writes.state === 'paused') return 'paused'
  const status = serviceStatus(service, now)
  if (status === 'error') return 'attention'
  if (status === 'unreachable') return 'unreachable'
  return status === 'ok' || status === 'warning' ? 'running' : 'unknown'
}

/** In one line what brings, sorts and plays music, and how that is; the rest is on Services. */
function WhatRuns({ settings, wishlist }: { settings: CategorySettings; wishlist: boolean }) {
  const { t } = useTranslation('admin')
  const now = useNow()
  const own = useAcquisitionServices()
  const services = useServices().data
  if (!services || own.isPending) return null
  const found: { name: string; how: How }[] = [
    ...(own.data ?? []).map((s) => ({
      name: s.role === 'sorter' ? t('sorter.title') : s.name,
      how: s.state === 'connected' ? ('running' as const) : s.state,
    })),
    ...services
      .filter(
        (s) =>
          s.id === settings.source?.serviceId ||
          settings.consumers.some((c) => c.serviceId === s.id),
      )
      .map((s) => ({ name: s.name, how: howIs(s, now) })),
  ]
  const groups = HOW.flatMap((how) => {
    const names = found.filter((f) => f.how === how).map((f) => f.name)
    return names.length > 0 ? [{ how, names: names.join(', ') }] : []
  })
  const byHand = wishlist && own.data && !own.data.some((s) => s.role === 'adapter')
  return (
    <div
      role="group"
      aria-label={t('musicSettings.runs.label')}
      className="flex flex-wrap items-center justify-between gap-x-6 gap-y-2 rounded-panel border border-line px-5 py-3 text-sm text-text-2"
    >
      <div className="min-w-0 flex-1 basis-72 break-words">
        <p>
          {groups.map(({ how, names }, index) => (
            <span key={how}>
              {index > 0 && ' · '}
              <span className={cn((how === 'attention' || how === 'unreachable') && 'text-warn')}>
                {t(`musicSettings.runs.${how}`, { names })}
              </span>
            </span>
          ))}
        </p>
        {own.isError && !own.data && <p>{t('ownService.unavailable')}</p>}
        {byHand && <p>{t('musicSettings.runs.byHand')}</p>}
      </div>
      <Button asChild size="sm">
        <Link to={wishlist ? OWN_SERVICES : OWN_SERVICES.pathname}>
          {t('musicSettings.runs.open')}
        </Link>
      </Button>
    </div>
  )
}

function MoreSettings({ settings }: { settings: CategorySettings }) {
  const { t } = useTranslation('admin')
  const { hash } = useLocation()
  // Open from the start for whoever still has to choose there. Decided once: it stays open while
  // they do.
  const [start] = useState<Section | 'none'>(
    settings.catalogs.length === 0 || settings.consumers.length === 0 ? 'services' : 'none',
  )
  const [open, setOpen] = useUrlState<Section | 'none'>(
    'section',
    z.enum([...SECTIONS, 'none']),
    start,
  )
  const hint = useAttention().data?.soundAnalysisHint
  const rows = useRef<HTMLDivElement>(null)
  const content: Record<Section, ReactNode> = {
    services: <RolesEditor settings={settings} />,
    discover: <RelevanceSettings settings={settings} />,
    quota: settings.requestFlow && (
      <CategoryQuotaForm key={JSON.stringify(settings.quota)} settings={settings} />
    ),
    follows: defaultCatalogOf(settings)?.followCapPerWeek != null && (
      <FollowCapSettings settings={settings} />
    ),
    mixes: (
      <MixesSection
        settings={settings}
        // The link goes with its section: focus moves to the one it opens.
        onOpenServices={() => rows.current?.querySelector<HTMLElement>('button')?.focus()}
      />
    ),
  }
  return (
    <section aria-labelledby="more-settings" className="flex flex-col gap-3">
      <h2 id="more-settings" className="type-display text-lg font-bold text-text">
        {t('musicSettings.more')}
      </h2>
      <div ref={rows} className="divide-y divide-line rounded-panel border border-line bg-night-1">
        {SECTIONS.filter((section) => content[section]).map((section) => (
          <div key={section}>
            <h3>
              <button
                type="button"
                aria-expanded={open === section}
                onClick={() => setOpen(open === section ? 'none' : section)}
                className="flex w-full cursor-pointer items-center gap-4 rounded-panel px-5 py-3.5 text-left"
              >
                <span className="min-w-0 flex-1">
                  <span className="block text-base font-semibold text-text">
                    {t(`musicSettings.sections.${section}.title`)}
                  </span>{' '}
                  <span className="block text-sm text-text-2">
                    {t(`musicSettings.sections.${section}.text`)}
                  </span>
                </span>
                {section === 'mixes' && hint && (
                  <StatusChip tone="info">{t('musicSettings.new')}</StatusChip>
                )}
                <ChevronDownIcon
                  aria-hidden
                  className={cn(
                    'size-5 shrink-0 text-text-3 motion-safe:transition-transform',
                    open === section && 'rotate-180',
                  )}
                />
              </button>
            </h3>
            {/* A link to a place in it needs its full height at once. */}
            <Disclosure open={open === section} instant={hash === MUSIC_SERVER.hash}>
              <div className="px-5 pt-2 pb-5">{content[section]}</div>
            </Disclosure>
          </div>
        ))}
      </div>
    </section>
  )
}
