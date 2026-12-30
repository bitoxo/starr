import type { ReactNode } from 'react'
import { useTranslation } from 'react-i18next'

import { Secret } from '@/components/Secret'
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

/** A new key, shown once, with the address its program needs. */
export function KeyDialog({
  value,
  title,
  text,
  hint,
  address,
  onClose,
}: {
  value: string | null
  title: string
  text: string
  /** What to do with the key. */
  hint: string
  /** A `Secret`, for the same list. */
  address: ReactNode
  onClose: () => void
}) {
  const { t } = useTranslation('admin')
  return (
    <Dialog open={value !== null} onOpenChange={(open) => !open && onClose()}>
      <DialogContent className="max-w-lg">
        <DialogHeader>
          <DialogTitle>{title}</DialogTitle>
          <DialogDescription>{text}</DialogDescription>
        </DialogHeader>
        <DialogBody>
          <dl className="flex flex-col gap-4 rounded-card bg-night-1 px-4 py-3.5">
            <Secret
              name={t('ownService.dialog.key')}
              value={value ?? ''}
              copy={t('ownService.dialog.copyKey')}
              hint={hint}
            />
            {address}
          </dl>
        </DialogBody>
        <DialogFooter>
          <Button variant="primary" onClick={onClose}>
            {t('ownService.dialog.done')}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}
