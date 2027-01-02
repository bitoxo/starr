import { type ReactNode, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'

import { type SourceMove, useMoveOpenAlbums, useSourceMove } from '@/api/categories'
import { useApiErrorMessage } from '@/api/errors'
import { ActionButton } from '@/components/ActionButton'
import { ConfirmDialog } from '@/components/ConfirmDialog'
import { useAnchor } from '@/lib/anchor'
import { OPEN_ALBUMS, serviceErrorKey } from '@/lib/services'
import { cn } from '@/lib/utils'

/** Reasons of the move itself; the others are errors of the service, as its check names them. */
const REASONS = [
  'in_progress',
  'writes_paused',
  'still_monitored',
  'stop_unconfirmed',
  'not_ours',
  'no_music_server',
  'no_natural_key',
] as const

function useReason() {
  const { t } = useTranslation('admin')
  return ({ code }: SourceMove['notMoved'][number], service: string) => {
    const known = REASONS.find((r) => r === code)
    if (known) return t(`categories.move.reasons.${known}`, { service })
    return t(serviceErrorKey(code), { defaultValue: t('services.errors.unknown') })
  }
}

/**
 * After switching between Lidarr and Starr: the open albums that stayed with the source
 * before, how many there are, and moving them. Shows nothing once none is left there.
 *
 * `step`: the text of the step it is on the way out of Lidarr (`LeavingLidarr`), which has the
 * frame and the title; shown as long as there is nothing to say about moving. `primary`: that step
 * is the next one.
 */
export function MoveOpenAlbums({ step, primary }: { step?: ReactNode; primary?: boolean }) {
  const { t } = useTranslation('admin')
  const errorMessage = useApiErrorMessage()
  const reason = useReason()
  const offer = useSourceMove().data
  const move = useMoveOpenAlbums()
  const [asking, setAsking] = useState(false)
  const shown =
    // Those of the last move are among them.
    offer?.to != null && (offer.albums > 0 || offer.moving > 0 || offer.staying > 0)
  const block = useAnchor<HTMLElement>(OPEN_ALBUMS.hash, shown)
  if (!offer?.to || !shown) {
    return step ? <p className="max-w-prose text-sm text-text-2">{step}</p> : null
  }
  const { albums, staying, moving, notMoved, ready, to } = offer
  const context = to
  // Nobody is left there to stop: only what comes next can be said.
  const removed = to === 'wishlist' && !offer.service
  // Without any other, the ones that stay are the status itself.
  const others = moving > 0 || albums > 0
  // One reason mostly holds for many albums.
  const stayed = new Map<string, string[]>()
  const service = offer.service ?? t('categories.move.removedSource')
  for (const album of notMoved) {
    const why = reason(album, service)
    stayed.set(why, [...(stayed.get(why) ?? []), `${album.artist} – ${album.title}`])
  }

  const start = async () => {
    try {
      await move.mutateAsync()
      if (to === 'service') toast(t('categories.move.done', { count: albums, service }))
    } catch (error) {
      toast.error(errorMessage(error))
    }
    setAsking(false)
  }

  return (
    <section
      ref={block}
      id={OPEN_ALBUMS.hash.slice(1)}
      aria-label={t('categories.move.title')}
      className={cn('flex flex-col gap-3', !step && 'rounded-card border border-line px-4 py-3')}
    >
      <div className="flex flex-col gap-1">
        {!step && <h3 className="font-medium text-text">{t('categories.move.title')}</h3>}
        <p role="status" className="max-w-prose text-sm text-text-2">
          {moving > 0
            ? t('categories.move.moving', {
                count: moving,
                service,
                context: removed ? 'removed' : undefined,
              })
            : albums > 0
              ? t('categories.move.open', { count: albums, service, context })
              : t('categories.move.left', { count: staying, service, context })}
        </p>
        {staying > 0 && others && (
          <p className="max-w-prose text-sm text-text-3">
            {t('categories.move.staying', { count: staying, service, context })}
          </p>
        )}
      </div>
      {moving === 0 && notMoved.length > 0 && (
        <div className="flex flex-col gap-1.5">
          <p className="text-sm text-warn">
            {t('categories.move.notMoved', { count: notMoved.length, service })}
          </p>
          <ul className="flex flex-col gap-3 text-sm">
            {[...stayed].map(([why, titles]) => (
              <li key={why} className="flex flex-col gap-1">
                <p className="max-w-prose text-text-2">{why}</p>
                <ul className="flex max-h-48 flex-col gap-1 overflow-y-auto text-text">
                  {titles.map((title, index) => (
                    <li key={index}>{title}</li>
                  ))}
                </ul>
              </li>
            ))}
          </ul>
        </div>
      )}
      {albums > 0 && moving === 0 && (
        <>
          <ActionButton
            className="self-start"
            variant={primary ? 'primary' : undefined}
            busy={move.isPending}
            disabled={!ready}
            onClick={() => setAsking(true)}
          >
            {t('categories.move.confirm', { count: albums })}
          </ActionButton>
          {!ready && (
            <p className="text-sm text-text-3">
              {t('categories.move.notReady', { service, context })}
            </p>
          )}
        </>
      )}
      <ConfirmDialog
        open={asking}
        onOpenChange={setAsking}
        title={t('categories.move.confirmTitle', { count: albums, service, context })}
        description={t('categories.move.confirmText', {
          service,
          context: removed ? 'removed' : context,
        })}
        confirmLabel={t('categories.move.confirm', { count: albums })}
        tone="primary"
        pending={move.isPending}
        onConfirm={() => void start()}
      >
        <p className="text-sm text-text-2">{t('categories.move.unchanged')}</p>
      </ConfirmDialog>
    </section>
  )
}
