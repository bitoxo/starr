import type { TFunction } from 'i18next'
import { CircleAlertIcon } from 'lucide-react'
import type { ReactNode } from 'react'

import type { CategoryName } from '@/api/requests'
import { CategoryDot } from '@/components/CategoryDot'
import { PosterThumb } from '@/components/PosterThumb'
import { ThumbSlot } from '@/components/RowCells'
import { NativeSelect } from '@/components/ui/native-select'
import { formatRelative } from '@/lib/format'
import { cn } from '@/lib/utils'

import { useCategoryLabel } from '../inbox/items'

/* What the tables of requests and downloads, and what opens from them, have in common. */

export const CATEGORIES = [
  'movies',
  'series',
  'music',
  'podcasts',
  'adult',
] as const satisfies CategoryName[]

export function FilterSelect({
  label,
  value,
  onChange,
  children,
}: {
  label: string
  value: string
  onChange: (value: string) => void
  children: ReactNode
}) {
  return (
    <label className="flex items-center gap-2 text-sm text-text-2">
      <span>{label}</span>
      <NativeSelect
        value={value}
        onChange={(e) => onChange(e.target.value)}
        className="h-9 max-w-64 rounded-full bg-night-1 text-sm"
      >
        {children}
      </NativeSelect>
    </label>
  )
}

/** With its albums or seasons: one artist or series can have several rows. */
export const fullTitle = (title: string, units: string | null) =>
  units ? `${title} – ${units}` : title

export function TitleCell({
  poster,
  title,
  year,
  category,
  extra,
  below,
  mark,
  onOpen,
  openLabel,
}: {
  poster?: string | null
  title: string
  year?: number | null
  category: CategoryName
  extra?: string | null
  /** What has no column of its own now. */
  below?: string | false
  mark?: ReactNode
  onOpen: () => void
  openLabel: string
}) {
  const label = useCategoryLabel()
  return (
    <div className="flex items-center gap-3">
      {/* One 32 × 48 slot in every row: titles start on the same x, rows keep one height. */}
      <ThumbSlot size="table" aria-hidden>
        <PosterThumb file={poster} title={title} category={category} fill />
      </ThumbSlot>
      <div className="flex min-w-0 flex-col leading-tight">
        <button
          type="button"
          onClick={onOpen}
          aria-label={openLabel}
          className="line-clamp-2 cursor-pointer text-left font-semibold wrap-anywhere text-text hover:underline"
        >
          {title}
          {year != null && (
            <span className="type-data ml-2 text-sm font-normal text-text-3">{year}</span>
          )}
        </button>
        <span className="flex flex-wrap items-center gap-x-2 text-sm text-text-2">
          <CategoryDot category={category} />
          <span className="shrink-0">{label(category)}</span>
          {extra && (
            <span className={cn('wrap-anywhere text-text-3', category !== 'music' && 'type-data')}>
              {extra}
            </span>
          )}
          {mark}
        </span>
        {below && <span className="text-sm wrap-anywhere text-text-3">{below}</span>}
      </div>
    </div>
  )
}

/**
 * A detail line under the chip: one line, the full text as a tooltip (and in the sheet). Its
 * width is capped at the column's, so a long reason truncates instead of widening the column;
 * the chip above keeps its full width. `whole`: Starr's own words, short enough to wrap.
 */
export function DetailLine({ whole = false, children }: { whole?: boolean; children: string }) {
  return (
    <p
      title={whole ? undefined : children}
      className={cn('max-w-full text-xs text-text-2 md:max-w-48', !whole && 'truncate')}
    >
      {children}
    </p>
  )
}

/** When a request that could not be handed to its source is tried again. */
export function retryLine(nextAt: string, t: TFunction<['admin', 'common']>): string {
  // A try that is due goes out with the next run, every five minutes.
  return new Date(nextAt).getTime() > Date.now()
    ? t('acquisitions.retrying', { when: formatRelative(nextAt) })
    : t('acquisitions.retryingSoon')
}

export function Fact({ label, children }: { label: string; children: ReactNode }) {
  return (
    <>
      <dt className="text-text-3">{label}</dt>
      <dd className="text-text">{children}</dd>
    </>
  )
}

export function Section({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="flex flex-col gap-2">
      <h3 className="type-label text-xs text-text-3">{title}</h3>
      {children}
    </section>
  )
}

export function Reason({ tone, children }: { tone: 'bad' | 'warn'; children: ReactNode }) {
  return (
    <p
      className={cn(
        'chip flex items-start gap-2 rounded-card px-3 py-2 text-sm break-words',
        tone === 'bad' ? '[--chip:var(--color-bad)]' : '[--chip:var(--color-warn)]',
      )}
    >
      <CircleAlertIcon aria-hidden className="mt-0.5 size-3.5 shrink-0" />
      <span>{children}</span>
    </p>
  )
}
