import { PencilLineIcon, Trash2Icon } from 'lucide-react'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'

import { useApiErrorMessage } from '@/api/errors'
import { mixCover, type MyMix, useSetMix } from '@/api/mixes'
import { FadeImage } from '@/components/FadeImage'
import { Button } from '@/components/ui/button'
import { Switch } from '@/components/ui/switch'
import { firstHeading, focusElement } from '@/lib/returnFocus'
import { cn } from '@/lib/utils'

/** For a control that had the focus and is gone. */
export function focusHeading() {
  const heading = firstHeading()
  if (heading) focusElement(heading, { quiet: true })
}

/** Says what went wrong with a change of the member's. */
export function useFailed() {
  const errorMessage = useApiErrorMessage()
  return (error: unknown) => void toast.error(errorMessage(error))
}

/**
 * Decorative: what it says is in the title beside it. The tile alone stands for one that is still
 * on its way, so that nothing moves when it comes, or doesn't load.
 */
export function MixCover({ mix, className }: { mix: MyMix; className?: string }) {
  const src = mix.coverVersion ? mixCover(mix.family, mix.coverVersion, mix.slot) : null
  const [broken, setBroken] = useState<string | null>(null)
  const Icon = { letGo: PencilLineIcon, deleted: Trash2Icon, removing: Trash2Icon }[
    mix.state as string
  ]
  return (
    <span
      data-mix-cover
      className={cn(
        'grid aspect-square place-items-center overflow-hidden rounded-card bg-night-2',
        className,
      )}
    >
      {src && src !== broken ? (
        <FadeImage
          src={src}
          alt=""
          width={1000}
          height={1000}
          loading="lazy"
          onError={() => setBroken(src)}
          className="size-full object-cover"
        />
      ) : (
        Icon && <Icon aria-hidden className="size-5 text-text-3" strokeWidth={1.75} />
      )}
    </span>
  )
}

/** Starts a mix afresh whose playlist the member changed or deleted. */
export function AgainButton({ mix, title }: { mix: MyMix; title: string }) {
  const { t } = useTranslation('member')
  const set = useSetMix()
  const failed = useFailed()
  return (
    <Button
      aria-label={t('forYou.state.againLabel', { title })}
      disabled={set.isPending}
      onClick={() =>
        // Not a callback of `mutate`: those end with the button.
        void set.mutateAsync({ family: mix.family, enabled: true }).then(focusHeading, failed)
      }
    >
      {t('forYou.state.again')}
    </Button>
  )
}

/** The switch of a kind, for all of its mixes, with what it is or does beside it. */
export function KindSwitch({
  mixes,
  text,
  className,
}: {
  /** All mixes of the kind. */
  mixes: MyMix[]
  text: string
  className?: string
}) {
  const { t } = useTranslation('member')
  const set = useSetMix()
  const failed = useFailed()
  const { family } = mixes[0]
  const id = `mix-${family}`
  return (
    <div className={cn('flex items-center justify-between gap-4', className)}>
      <div className="flex min-w-0 flex-col">
        <label htmlFor={id} className="text-base font-semibold text-text">
          {t(`forYou.family.${family}.name`)}
        </label>
        <span id={`${id}-text`} className="text-sm text-text-2">
          {text}
        </span>
      </div>
      <Switch
        id={id}
        aria-describedby={`${id}-text`}
        checked={mixes.some(({ enabled }) => enabled)}
        // Not disabled meanwhile: that would take the focus from it.
        onCheckedChange={(enabled) => {
          if (!set.isPending) set.mutate({ family, enabled }, { onError: failed })
        }}
      />
    </div>
  )
}
