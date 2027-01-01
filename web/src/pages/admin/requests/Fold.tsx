import { ChevronDownIcon } from 'lucide-react'
import { type ReactNode, useId, useState } from 'react'

import { Disclosure } from '@/components/Disclosure'
import { cn } from '@/lib/utils'

/** A part of an opened request that stays closed until somebody wants it. */
export function Fold({ label, children }: { label: string; children: ReactNode }) {
  const [open, setOpen] = useState(false)
  const contentId = useId()
  return (
    <section className="border-t border-line">
      <h3>
        <button
          type="button"
          aria-expanded={open}
          aria-controls={contentId}
          onClick={() => setOpen(!open)}
          className="flex min-h-12 w-full cursor-pointer items-center justify-between gap-3 rounded-control text-left font-semibold text-text-2 transition-colors hover:text-text"
        >
          {label}
          <ChevronDownIcon
            aria-hidden
            className={cn(
              'size-4 shrink-0 text-text-3 transition-transform duration-(--dur-1)',
              open && 'rotate-180',
            )}
          />
        </button>
      </h3>
      <div id={contentId} className="empty:hidden">
        <Disclosure open={open}>
          <div className="pt-1 pb-5">{children}</div>
        </Disclosure>
      </div>
    </section>
  )
}
