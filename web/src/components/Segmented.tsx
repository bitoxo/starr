import type { ReactNode } from 'react'

import { Marker } from '@/components/Marker'
import { cn } from '@/lib/utils'

/** One of a few values, side by side: a filter of an admin table. */
export function Segmented<T extends string>({
  label,
  options,
  value,
  onChange,
  render,
}: {
  label: string
  options: readonly T[]
  value: T
  onChange: (value: T) => void
  render: (value: T) => ReactNode
}) {
  return (
    <div
      role="radiogroup"
      aria-label={label}
      data-marker-row
      className="isolate inline-flex flex-wrap rounded-full border border-line bg-night-1 p-0.5"
    >
      {options.map((option) => (
        <button
          key={option}
          type="button"
          role="radio"
          aria-checked={value === option}
          onClick={() => onChange(option)}
          className={cn(
            'relative min-h-8 cursor-pointer rounded-full px-3 py-1 text-sm text-text-2 transition-colors hover:text-text max-lg:min-h-11',
            value === option && 'text-text',
          )}
        >
          {value === option && <Marker />}
          {render(option)}
        </button>
      ))}
    </div>
  )
}
