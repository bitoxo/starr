import { useId } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'

import { useCategories } from '@/api/categories'
import { useApiErrorMessage } from '@/api/errors'
import { useSetLibraryScans } from '@/api/libraries'
import type { Service } from '@/api/services'
import { Switch } from '@/components/ui/switch'

/**
 * Whether Starr has this music server scan once an album's files are in place. Only where it does
 * so at all: music comes from Starr's own list, and the server is watched for it. Takes effect at
 * once, unlike the fields around it.
 */
export function LibraryScans({ service }: { service: Service }) {
  const { t } = useTranslation('admin')
  const errorMessage = useApiErrorMessage()
  const set = useSetLibraryScans()
  const music = useCategories().data?.find((c) => c.category === 'music')
  const scans = music?.consumers.find((c) => c.serviceId === service.id)?.scans
  const id = useId()
  if (!scans) return null
  return (
    <div className="flex items-start gap-3 border-t border-line pt-5">
      <Switch
        id={id}
        checked={set.isPending ? set.variables.on : scans.on}
        busy={set.isPending}
        onCheckedChange={(on) =>
          set.mutate(
            { serviceId: service.id, on },
            { onError: (error) => toast.error(errorMessage(error)) },
          )
        }
        aria-describedby={`${id}-hint`}
        className="mt-1"
      />
      <div className="flex flex-col gap-1">
        <label htmlFor={id} className="text-base font-medium text-text">
          {t('services.scans.label')}
        </label>
        <p id={`${id}-hint`} className="text-sm text-text-2">
          {t('services.scans.hint', { name: service.name })}
          {scans.on && scans.paused && <> {t('services.scans.paused')}</>}
        </p>
      </div>
    </div>
  )
}
