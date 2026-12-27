import { Dialog as DialogPrimitive } from 'radix-ui'
import { type CSSProperties, type ReactNode, useLayoutEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'

import type { TitleRef } from '@/api/discover'
import { useApiErrorMessage } from '@/api/errors'
import { QueryError } from '@/components/QueryError'
import { Skeleton } from '@/components/Skeleton'
import type { BrowseCategory } from '@/components/shell/nav'
import { Button } from '@/components/ui/button'
import { categoryOfKind, isNotFound, isNotReady } from '@/lib/detail'
import { cssUrl, flownCover, landCover } from '@/lib/coverMorph'
import { useDetailClose } from '@/lib/detailStage'
import { useTitleSheet } from '@/lib/useTitleSheet'
import { cn } from '@/lib/utils'

/**
 * The detail cover (or its skeleton), where the poster that opened the title lands
 * (`lib/coverMorph.ts`). The poster's picture stays below what comes (`.flown-cover`), so the cover
 * neither flashes nor fades in after landing.
 */
export function MorphTarget({ children, className }: { children: ReactNode; className?: string }) {
  const node = useRef<HTMLSpanElement>(null)
  const { raw } = useTitleSheet()
  const [flown] = useState(() => flownCover(raw))
  useLayoutEffect(() => {
    if (node.current) landCover(node.current, raw)
  }, [raw])
  return (
    <span
      ref={node}
      data-cover-target
      className={cn(
        'relative block',
        flown && 'flown-cover **:data-skeleton:animate-none',
        className,
      )}
      style={flown ? ({ '--flown-cover': cssUrl(flown) } as CSSProperties) : undefined}
    >
      {children}
    </span>
  )
}

/**
 * What a view shows before its data is there: the skeleton in the view's shape, "not found" at once
 * for a title the catalog does not know, or the error with a retry.
 */
export function DetailLoad({
  kind,
  error,
  onRetry,
}: {
  kind: TitleRef['kind']
  error: unknown
  onRetry: () => void
}) {
  const { t } = useTranslation('member')
  const errorMessage = useApiErrorMessage()
  if (error != null && isNotFound(error)) return <NotFound />
  const category = categoryOfKind(kind)
  if (error != null && isNotReady(error) && category) return <NotAvailable category={category} />
  if (error != null) {
    return (
      <div className="flex flex-col gap-5 px-5 pt-20 pb-10 sm:px-10">
        <DialogPrimitive.Title className="type-display text-2xl font-bold text-text">
          {t('detail.loadError')}
        </DialogPrimitive.Title>
        <QueryError message={errorMessage(error)} onRetry={onRetry} />
      </div>
    )
  }
  return <DetailSkeleton kind={kind} />
}

/** "Not found", shown at once for an unknown or malformed `?title=`. */
export function NotFound() {
  const { t } = useTranslation(['member', 'common'])
  const close = useDetailClose()
  return (
    <div className="flex min-h-[50vh] flex-col items-start justify-center gap-3 px-5 py-20 sm:px-10">
      <DialogPrimitive.Title className="type-display text-3xl font-extrabold text-text">
        {t('detail.notFoundTitle')}
      </DialogPrimitive.Title>
      <p className="max-w-prose text-base text-text-2">{t('detail.notFoundText')}</p>
      <Button className="mt-2" onClick={close}>
        {t('common:actions.close')}
      </Button>
    </div>
  )
}

/**
 * The title's category is switched on but not ready (an album opened from "My requests" while music
 * isn't): the same neutral note as its Discover page, never why.
 */
function NotAvailable({ category }: { category: BrowseCategory }) {
  const { t } = useTranslation(['member', 'common'])
  const close = useDetailClose()
  return (
    <div className="flex min-h-[50vh] flex-col items-start justify-center gap-3 px-5 py-20 sm:px-10">
      <DialogPrimitive.Title className="type-display text-3xl font-extrabold text-text">
        {t(`discover.notAvailable.${category}`)}
      </DialogPrimitive.Title>
      <p className="max-w-prose text-base text-text-2">{t('discover.notAvailableHint')}</p>
      <Button className="mt-2" onClick={close}>
        {t('common:actions.close')}
      </Button>
    </div>
  )
}

/** The overlay's shape while the title loads: backdrop, cover, title lines, tabs. */
function DetailSkeleton({ kind }: { kind: TitleRef['kind'] }) {
  const { t } = useTranslation('member')
  const music = kind === 'album' || kind === 'artist' || kind === 'label' || kind === 'podcast'
  return (
    <div aria-busy className="flex flex-col">
      <DialogPrimitive.Title className="sr-only">{t('detail.loading')}</DialogPrimitive.Title>
      {music ? (
        <div className="h-16 sm:h-20" />
      ) : (
        <Skeleton className="aspect-[21/8] min-h-56 w-full rounded-none" />
      )}
      <div
        className={cn(
          'grid items-end gap-4 px-5 sm:gap-6 sm:px-10',
          music
            ? 'grid-cols-[7rem_minmax(0,1fr)] sm:grid-cols-[11rem_minmax(0,1fr)]'
            : '-mt-20 grid-cols-[6rem_minmax(0,1fr)] sm:-mt-28 sm:grid-cols-[9.5rem_minmax(0,1fr)]',
        )}
      >
        <MorphTarget>
          <Skeleton
            className={cn(
              'w-full',
              kind === 'artist'
                ? 'aspect-square rounded-full'
                : music
                  ? 'aspect-square rounded-card'
                  : 'aspect-2/3 rounded-card',
            )}
          />
        </MorphTarget>
        <div className="flex flex-col gap-3 pb-1">
          <Skeleton className="h-4 w-24" />
          <Skeleton className="h-9 w-2/3" />
          <Skeleton className="h-4 w-1/2" />
        </div>
      </div>
      <div className="flex gap-3 px-5 pt-8 sm:px-10">
        <Skeleton className="h-9 w-24" />
        <Skeleton className="h-9 w-24" />
        <Skeleton className="h-9 w-24" />
      </div>
      <div className="flex flex-col gap-2 px-5 pt-6 pb-10 sm:px-10">
        <Skeleton className="h-4 w-full max-w-2xl" />
        <Skeleton className="h-4 w-full max-w-xl" />
        <Skeleton className="h-4 w-full max-w-lg" />
      </div>
    </div>
  )
}
