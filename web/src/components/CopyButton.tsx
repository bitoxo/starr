import { CheckIcon, CopyIcon } from 'lucide-react'
import { useRef } from 'react'

import { IconSwap } from '@/components/IconSwap'
import { selectText, useCopy } from '@/lib/copy'
import { PRESS } from '@/lib/motion'
import { cn } from '@/lib/utils'

/**
 * Copies `value`, which stands beside it; says "Copied." in a live region, or selects the value
 * and says how to copy it by hand.
 */
export function CopyButton({ value, label }: { value: string; label: string }) {
  const button = useRef<HTMLButtonElement>(null)
  const { copy, copied, message } = useCopy()
  const select = () => {
    const beside = button.current?.parentElement
    if (beside) selectText(beside, value)
  }
  return (
    <>
      <button
        ref={button}
        type="button"
        aria-label={label}
        onClick={() => void copy(value, select)}
        className={cn(
          'grid size-8 shrink-0 cursor-pointer place-items-center rounded-full text-text-3 transition-[color,background-color,scale] hover:bg-night-2 hover:text-text max-lg:size-11',
          PRESS,
        )}
      >
        <IconSwap swapped={copied} from={<CopyIcon />} to={<CheckIcon className="text-ok" />} />
      </button>
      <span role="status" className="text-xs text-text-3">
        {message}
      </span>
    </>
  )
}
