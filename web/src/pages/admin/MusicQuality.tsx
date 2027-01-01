import { useId } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'

import {
  type MusicQuality as Quality,
  useMusicQuality,
  useSetMusicQuality,
} from '@/api/acquisitionServices'
import { useApiErrorMessage } from '@/api/errors'
import { QueryError } from '@/components/QueryError'
import { Skeleton } from '@/components/Skeleton'
import { Label } from '@/components/ui/label'
import { NativeSelect } from '@/components/ui/native-select'

const QUALITIES: Quality[] = ['best', 'lossless', 'compact']

/** In which quality music is wanted; every service is told. */
export function MusicQuality() {
  const { t } = useTranslation('admin')
  const errorMessage = useApiErrorMessage()
  const quality = useMusicQuality(true)
  const set = useSetMusicQuality()
  const id = useId()
  if (!quality.data) {
    return quality.isError ? (
      <QueryError onRetry={() => void quality.refetch()} />
    ) : (
      <Skeleton className="h-16 w-full sm:max-w-xs" />
    )
  }
  const value = set.isPending ? set.variables : quality.data.quality
  return (
    <div className="flex flex-col gap-1.5">
      <Label htmlFor={id}>{t('ownService.quality.label')}</Label>
      <div className="grid sm:max-w-xs">
        <NativeSelect
          id={id}
          value={value}
          aria-describedby={`${id}-hint`}
          onChange={(event) =>
            set.mutate(event.target.value as Quality, {
              onError: (error) => toast.error(errorMessage(error)),
            })
          }
        >
          {QUALITIES.map((q) => (
            <option key={q} value={q}>
              {t(`ownService.quality.${q}`)}
            </option>
          ))}
        </NativeSelect>
      </div>
      <p id={`${id}-hint`} className="max-w-prose text-sm text-text-3">
        {t('ownService.quality.hint')}
      </p>
    </div>
  )
}
