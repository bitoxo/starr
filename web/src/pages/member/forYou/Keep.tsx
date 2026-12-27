import { CheckIcon } from 'lucide-react'
import { useId } from 'react'
import { useTranslation } from 'react-i18next'

import { type KeptEdition, type MyMix, useKeepMix } from '@/api/mixes'

import { focusHeading, useFailed } from './parts'
import { ActionButton } from '@/components/ActionButton'

/** "Keep this edition", and how that stands once the member asked for it. */
export function Keep({ mix, canKeep }: { mix: MyMix; canKeep: boolean }) {
  const { t } = useTranslation('member')
  const keep = useKeepMix()
  const failed = useFailed()
  const hint = useId()
  const { kept } = mix
  const again = kept?.state === 'noTracks' || kept?.state === 'refused'
  const said = useKeptWords(kept)
  return (
    <div className="flex flex-col items-start">
      {/* Always there, so that what comes into it is read out. */}
      <p
        role="status"
        className="max-w-prose text-base break-words text-text-2 not-empty:not-last:mb-3"
      >
        {kept?.state === 'kept' && (
          <CheckIcon aria-hidden className="mr-1.5 inline size-4 align-[-0.125em] text-ok" />
        )}
        {said}
      </p>
      {canKeep && (!kept || again) && (
        <>
          <ActionButton
            aria-describedby={again ? undefined : hint}
            busy={keep.isPending}
            onClick={() =>
              // The button goes with the answer. Not a callback of `mutate`: those end with it.
              void keep.mutateAsync(mix).then(focusHeading, failed)
            }
          >
            {t(again ? 'forYou.keep.again' : 'forYou.keep.button')}
          </ActionButton>
          {!again && (
            <p id={hint} className="mt-2 max-w-prose text-sm text-text-2">
              {t('forYou.keep.hint')}
            </p>
          )}
        </>
      )}
    </div>
  )
}

function useKeptWords(kept: KeptEdition | null | undefined): string | null {
  const { t } = useTranslation('member')
  if (!kept) return null
  const { state, name, delayed } = kept
  return t(`forYou.keep.${state === 'waiting' && delayed ? 'delayed' : state}`, { name })
}
