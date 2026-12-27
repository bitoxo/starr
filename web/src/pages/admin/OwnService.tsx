import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'

import {
  useAcquisitionKey,
  useCreateAcquisitionKey,
  useRevokeAcquisitionKey,
} from '@/api/acquisitionKey'
import { useApiErrorMessage } from '@/api/errors'
import { ActionButton } from '@/components/ActionButton'
import { ConfirmDialog } from '@/components/ConfirmDialog'
import { Secret } from '@/components/Secret'
import { StatusChip } from '@/components/StatusChip'
import { Button } from '@/components/ui/button'
import {
  Dialog,
  DialogBody,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'
import { ElevationCancelled, useElevation } from '@/lib/elevation'
import { formatDateTime, formatRelative } from '@/lib/format'

const DOCS = 'https://github.com/bitoxo/starr/blob/main/docs/own-service.md'
const ADDRESS = '/api/v1/acquisition/wanted'

/**
 * The key for a service the admin runs, which reads the wishlist and reports how far it is. Shown
 * while the wishlist is the source of music, and afterwards as long as there is a key: it goes on
 * working for the albums still on the list, so it must stay visible and revocable.
 */
export function OwnService({ wishlist }: { wishlist: boolean }) {
  const { t } = useTranslation(['admin', 'common'])
  const errorMessage = useApiErrorMessage()
  const info = useAcquisitionKey()
  const create = useCreateAcquisitionKey()
  const revoke = useRevokeAcquisitionKey()
  const elevation = useElevation()
  const [asking, setAsking] = useState<'replace' | 'revoke' | null>(null)
  /** Shown once, in the dialog; gone when it closes. */
  const [created, setCreated] = useState<string | null>(null)
  const key = info.data?.key
  if (info.isError) {
    return (
      <div role="alert" className="flex flex-wrap items-center gap-2 border-t border-line pt-3">
        <p className="text-sm text-bad">{t('ownService.unavailable')}</p>
        <Button size="sm" onClick={() => void info.refetch()}>
          {t('common:actions.retry')}
        </Button>
      </div>
    )
  }
  if (!info.data || (!wishlist && !key)) return null

  const newKey = async () => {
    setAsking(null)
    try {
      const { key } = await elevation.run(() => create.mutateAsync())
      setCreated(key)
      create.reset()
    } catch (error) {
      if (!(error instanceof ElevationCancelled)) toast.error(errorMessage(error))
    }
  }

  return (
    <section
      aria-label={t('ownService.title')}
      className="flex flex-col gap-3 border-t border-line pt-3"
    >
      <div>
        <div className="flex flex-wrap items-center gap-2">
          <h5 className="font-medium text-text">{t('ownService.title')}</h5>
          <StatusChip tone="neutral">{t('ownService.experimental')}</StatusChip>
        </div>
        <p className="max-w-prose text-sm text-text-2">
          {t(wishlist ? 'ownService.text' : 'ownService.textLeft')}{' '}
          <a
            href={DOCS}
            target="_blank"
            rel="noreferrer"
            className="text-text underline underline-offset-4"
          >
            {t('ownService.docs')}
          </a>
        </p>
      </div>
      {key && (
        <p className="text-sm text-text-2">
          {t('ownService.since', { when: formatDateTime(key.createdAt) })}{' '}
          {key.lastUsedAt
            ? t('ownService.lastUsed', { when: formatRelative(key.lastUsedAt) })
            : t('ownService.unused')}
        </p>
      )}
      <div className="flex flex-wrap gap-2">
        {key ? (
          <>
            <ActionButton size="sm" busy={create.isPending} onClick={() => setAsking('replace')}>
              {t('ownService.replace')}
            </ActionButton>
            <Button size="sm" variant="ghost" onClick={() => setAsking('revoke')}>
              {t('ownService.revoke')}
            </Button>
          </>
        ) : (
          <ActionButton size="sm" busy={create.isPending} onClick={() => void newKey()}>
            {t('ownService.create')}
          </ActionButton>
        )}
      </div>
      <ConfirmDialog
        open={asking === 'replace'}
        onOpenChange={(open) => !open && setAsking(null)}
        title={t('ownService.replaceTitle')}
        description={t('ownService.replaceText')}
        confirmLabel={t('ownService.replace')}
        onConfirm={() => void newKey()}
      />
      <ConfirmDialog
        open={asking === 'revoke'}
        onOpenChange={(open) => !open && setAsking(null)}
        title={t('ownService.revokeTitle')}
        description={t('ownService.revokeText')}
        confirmLabel={t('ownService.revoke')}
        pending={revoke.isPending}
        onConfirm={() =>
          revoke.mutate(undefined, {
            onSuccess: () => {
              setAsking(null)
              toast(t('ownService.revoked'))
            },
            onError: (error) => toast.error(errorMessage(error)),
          })
        }
      />
      <Dialog open={created !== null} onOpenChange={(open) => !open && setCreated(null)}>
        <DialogContent className="max-w-lg">
          <DialogHeader>
            <DialogTitle>{t('ownService.dialog.title')}</DialogTitle>
            <DialogDescription>{t('ownService.dialog.text')}</DialogDescription>
          </DialogHeader>
          <DialogBody>
            <dl className="flex flex-col gap-4 rounded-card bg-night-1 px-4 py-3.5">
              <Secret
                name={t('ownService.dialog.key')}
                value={created ?? ''}
                copy={t('ownService.dialog.copyKey')}
                hint={t('ownService.dialog.once')}
              />
              <Secret
                name={t('ownService.dialog.address')}
                value={new URL(ADDRESS, window.location.origin).href}
                copy={t('ownService.dialog.copyAddress')}
                hint={t('ownService.dialog.addressHint')}
              />
            </dl>
          </DialogBody>
          <DialogFooter>
            <Button variant="primary" onClick={() => setCreated(null)}>
              {t('ownService.dialog.done')}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
      {elevation.dialog}
    </section>
  )
}
