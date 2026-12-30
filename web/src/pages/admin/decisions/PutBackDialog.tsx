import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'

import { useApiErrorMessage } from '@/api/errors'
import { usePutBack } from '@/api/sorting'
import { ConfirmDialog } from '@/components/ConfirmDialog'

import type { CorrectableAlbum } from './CorrectAlbumDialog'
import { useServerNames } from './servers'

/** What went to the bin last returns: what that means before it is done. */
export function PutBackDialog({
  album,
  changed,
  open,
  onClose,
}: {
  album: CorrectableAlbum
  /** The files are others by now than those of `album`. */
  changed: boolean
  open: boolean
  onClose: () => void
}) {
  const { t } = useTranslation(['admin', 'common'])
  const errorMessage = useApiErrorMessage()
  const servers = useServerNames()
  const putBack = usePutBack()
  const { acquisitionId: id, title, run, choices } = album
  const bin = choices.putBack
  const confirm = async () => {
    if (changed) {
      toast.error(t('common:apiErrors.acquisitions.outdated'))
      onClose()
      return
    }
    try {
      await putBack.mutateAsync({ id, run })
      toast(t('decisions.putBack.done', { title }))
    } catch (error) {
      toast.error(errorMessage(error))
    }
    onClose()
  }
  return (
    <ConfirmDialog
      open={open}
      onOpenChange={(next) => !next && onClose()}
      title={t('decisions.putBack.title')}
      description={
        bin?.same
          ? t('decisions.putBack.same')
          : t('decisions.putBack.text', { count: bin?.files ?? 0 })
      }
      confirmLabel={t('decisions.putBack.action')}
      tone="primary"
      pending={putBack.isPending}
      onConfirm={() => void confirm()}
    >
      <ul className="flex list-disc flex-col gap-1 pl-5 text-sm text-text-2 marker:text-text-3">
        {/* Another edition of the same music says nothing about the files themselves. */}
        {!bin?.same && <li>{t('decisions.putBack.right')}</li>}
        {!bin?.same && !choices.arrived && <li>{t('decisions.putBack.arrives')}</li>}
        {choices.there && <li>{t('decisions.correct.effect.lost', { servers })}</li>}
        <li>{t('decisions.putBack.again')}</li>
      </ul>
    </ConfirmDialog>
  )
}
