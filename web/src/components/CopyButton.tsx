import { CheckIcon, CopyIcon } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'

/** Copies `value`; says "Copied." in a live region, or how to copy it by hand. */
export function CopyButton({ value, label }: { value: string; label: string }) {
  const { t } = useTranslation('member')
  const [said, setSaid] = useState<'copied' | 'failed' | null>(null)
  const timer = useRef<number | undefined>(undefined)
  useEffect(() => () => window.clearTimeout(timer.current), [])
  const copy = async () => {
    window.clearTimeout(timer.current)
    try {
      await navigator.clipboard.writeText(value)
      setSaid('copied')
    } catch {
      // Clipboard blocked (plain http, permissions): the text stays selectable.
      setSaid('failed')
    }
    timer.current = window.setTimeout(() => setSaid(null), 3000)
  }
  return (
    <>
      <button
        type="button"
        aria-label={label}
        onClick={() => void copy()}
        className="grid size-8 shrink-0 cursor-pointer place-items-center rounded-full text-text-3 transition-colors hover:bg-night-2 hover:text-text max-lg:size-11"
      >
        {said === 'copied' ? (
          <CheckIcon aria-hidden className="size-4 text-ok" />
        ) : (
          <CopyIcon aria-hidden className="size-4" />
        )}
      </button>
      <span role="status" className="text-xs text-text-3">
        {said && t(said === 'copied' ? 'services.copied' : 'services.copyFailed')}
      </span>
    </>
  )
}
