import type { MouseEvent, ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, useLocation } from 'react-router'

import { useDiscoverCategories } from '@/api/discover'
import type { PlayImport } from '@/api/plays'
import { formatNumber, formatPercent } from '@/lib/format'
import { titleRefParam } from '@/lib/seasons'
import { cn } from '@/lib/utils'
import { useTitleSheet } from '@/lib/useTitleSheet'

/** "68,400 plays". */
export function usePlaysText() {
  const { t } = useTranslation('member')
  return (count: number) => t('listening.plays', { count, number: formatNumber(count) })
}

/** One way plays come in: what it is, where it stands, and what can be done now. */
export function SourceCard({
  title,
  chip,
  children,
  actions,
}: {
  title: string
  chip?: ReactNode
  children: ReactNode
  actions?: ReactNode
}) {
  return (
    <li className="flex flex-col gap-4 rounded-card border border-line bg-night-1 p-5 sm:flex-row sm:items-center sm:justify-between sm:gap-8">
      <div className="flex min-w-0 flex-1 flex-col gap-2">
        <div className="flex flex-wrap items-center gap-x-3 gap-y-1.5">
          <h3 className="type-display text-xl font-bold text-text">{title}</h3>
          {chip}
        </div>
        <div className="flex max-w-prose flex-col gap-2 text-base text-text-2">{children}</div>
      </div>
      {actions && (
        <div className="flex shrink-0 flex-wrap items-center gap-2 sm:justify-end">{actions}</div>
      )}
    </li>
  )
}

/** How far something is, 0–1, with the percentage beside it. */
export function Progress({ value, label }: { value: number; label: string }) {
  const fraction = Math.min(1, Math.max(0, value))
  return (
    <div className="flex items-center gap-3">
      <span
        role="progressbar"
        aria-label={label}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={Math.round(fraction * 100)}
        className="h-1.5 min-w-0 flex-1 overflow-hidden rounded-full bg-line"
      >
        <span
          className="block h-full rounded-full bg-info"
          style={{ width: formatWidth(fraction) }}
        />
      </span>
      <span className="type-data w-11 text-right text-sm text-text">{formatPercent(fraction)}</span>
    </div>
  )
}

const formatWidth = (fraction: number) => `${Math.round(fraction * 100)}%`

/** The progress of an import under way; nothing until its size is known. */
export function ImportProgress({ playImport }: { playImport: PlayImport }) {
  const { t } = useTranslation('member')
  if (playImport.state !== 'running' || playImport.plays === 0) return null
  return (
    <Progress value={playImport.processed / playImport.plays} label={t('listening.importing')} />
  )
}

export interface Figure {
  name: string
  value: number
}

/** Names and numbers, one per line; nothing without any. */
export function Figures({ figures }: { figures: Figure[] }) {
  if (figures.length === 0) return null
  return (
    <dl className="divide-y divide-line rounded-card bg-night-1 px-4">
      {figures.map(({ name, value }) => (
        <div key={name} className="flex items-baseline justify-between gap-4 py-3">
          <dt className="text-base text-text-2">{name}</dt>
          <dd className="type-data text-right text-base font-semibold text-text">
            {formatNumber(value)}
          </dd>
        </div>
      ))}
    </dl>
  )
}

/** What became of the plays of a finished import, beyond those it added. */
export function useResultFigures() {
  const { t } = useTranslation('member')
  return (result: NonNullable<PlayImport['result']>): Figure[] =>
    [
      { name: t('listening.result.alreadyThere'), value: result.alreadyThere },
      { name: t('listening.result.notStored'), value: result.notStored },
      { name: t('listening.result.unreadable'), value: result.unreadable },
    ].filter((figure) => figure.value > 0)
}

/**
 * An artist's name, linked to the artist's page where their MusicBrainz ID is known and music can
 * be browsed; plain text otherwise. Nothing is read about the artist before the click.
 */
export function ArtistName({
  name,
  mbid,
  className,
}: {
  name: string
  mbid?: string | null
  className?: string
}) {
  const location = useLocation()
  const { open } = useTitleSheet()
  const browsable = useDiscoverCategories().data?.some(
    (c) => c.category === 'music' && c.discoverReady,
  )
  if (!mbid || !browsable) return <span className={className}>{name}</span>
  const ref = { kind: 'artist', id: mbid } as const
  // A real address (new tab, copy link); a plain click opens the overlay in place.
  const params = new URLSearchParams(location.search)
  params.set('title', titleRefParam(ref))
  const onClick = (event: MouseEvent<HTMLAnchorElement>) => {
    if (event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) {
      return
    }
    event.preventDefault()
    open(ref)
  }
  return (
    <Link
      to={{ pathname: location.pathname, search: `?${params.toString()}` }}
      onClick={onClick}
      className={cn('underline-offset-4 hover:underline', className)}
    >
      {name}
    </Link>
  )
}
