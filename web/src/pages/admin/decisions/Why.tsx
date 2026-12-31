import { ChevronDownIcon } from 'lucide-react'
import { type ReactNode, useId, useState } from 'react'
import { useTranslation } from 'react-i18next'

import { Disclosure } from '@/components/Disclosure'
import { Button } from '@/components/ui/button'
import { cn } from '@/lib/utils'

/** "Why?", with the reasons below it once it is asked. */
export function Why({ title, children }: { title: string; children: ReactNode }) {
  const { t } = useTranslation('admin')
  const [open, setOpen] = useState(false)
  const reasonsId = useId()
  return (
    <>
      <Button
        size="sm"
        variant="ghost"
        aria-expanded={open}
        aria-controls={reasonsId}
        aria-label={t('decisions.why.label', { title })}
        onClick={() => setOpen(!open)}
        className="-ml-3"
      >
        {t('decisions.why.open')}
        <ChevronDownIcon
          aria-hidden
          className={cn('transition-transform duration-(--dur-1)', open && 'rotate-180')}
        />
      </Button>
      <div id={reasonsId} className="w-full empty:hidden">
        <Disclosure open={open}>
          <Reasons>{children}</Reasons>
        </Disclosure>
      </div>
    </>
  )
}

/** The room to the sentence belongs to what opens. */
const Reasons = ({ children }: { children: ReactNode }) => (
  <div className="flex flex-col gap-2 pt-1 pb-2">{children}</div>
)
