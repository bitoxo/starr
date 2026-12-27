import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'

import { useApiErrorMessage } from '@/api/errors'
import { useMarkArrived, type WishlistAlbum } from '@/api/requests'
import { ConfirmDialog } from '@/components/ConfirmDialog'

import { AdminDocsLink } from './AdminDocsLink'

/** Mark an album as arrived that Starr does not recognise by itself, and why that may be. */
export function MarkArrivedDialog({
  album,
  onClose,
}: {
  album: WishlistAlbum | null
  onClose: () => void
}) {
  const { t } = useTranslation('admin')
  const errorMessage = useApiErrorMessage()
  const mark = useMarkArrived()
  const partly = album?.state === 'partially_available'
  const run = async () => {
    if (!album) return
    try {
      await mark.mutateAsync(album.id)
      toast(t('wishlist.arrived.done', { title: album.title }))
    } catch (error) {
      toast.error(errorMessage(error))
    }
    onClose()
  }
  return (
    <ConfirmDialog
      open={album !== null}
      onOpenChange={(open) => !open && onClose()}
      title={t('wishlist.arrived.title', { title: album?.title })}
      description={t('wishlist.arrived.text', { count: album?.requests.length ?? 1 })}
      confirmLabel={t('wishlist.arrived.confirm')}
      tone="primary"
      pending={mark.isPending}
      onConfirm={() => void run()}
    >
      <div className="flex flex-col gap-2 text-sm text-text-2">
        <p>{t('wishlist.arrived.why')}</p>
        <ul className="flex list-disc flex-col gap-1 pl-5 marker:text-text-3">
          <li>{t(partly ? 'wishlist.arrived.editionPartly' : 'wishlist.arrived.edition')}</li>
          <li>{t('wishlist.arrived.tags')}</li>
        </ul>
        <p>{t('wishlist.arrived.undo')}</p>
        <AdminDocsLink topic="tagFiles" />
      </div>
    </ConfirmDialog>
  )
}
