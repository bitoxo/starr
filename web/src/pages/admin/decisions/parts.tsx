import { type ReactNode, useEffect, useRef } from 'react'

/** A choice as a card: the whole of it can be pressed. */
export function Choice({
  name,
  checked,
  disabled = false,
  describedBy,
  onChange,
  label,
  children,
}: {
  name: string
  checked: boolean
  disabled?: boolean
  describedBy?: string
  onChange: () => void
  label: ReactNode
  children?: ReactNode
}) {
  return (
    <label className="flex cursor-pointer items-start gap-3 rounded-card border border-line bg-night-1 px-4 py-3 transition-colors has-checked:border-text has-disabled:cursor-default has-focus-visible:outline-2 has-focus-visible:outline-polaris">
      <input
        type="radio"
        name={name}
        checked={checked}
        disabled={disabled}
        aria-describedby={describedBy}
        onChange={onChange}
        className="mt-1 size-4 shrink-0 accent-text outline-none"
      />
      <span className="flex min-w-0 flex-1 flex-col gap-0.5">
        <span className="text-base font-semibold break-words text-text">{label}</span>{' '}
        <span className="text-sm break-words text-text-2">{children}</span>
      </span>
    </label>
  )
}

/**
 * What a choice does, right below it. It comes into view on a phone too: nobody shall confirm what
 * they have not seen.
 */
export function EffectBox({
  id,
  title,
  children,
}: {
  id?: string
  title: string
  children: ReactNode
}) {
  const box = useRef<HTMLDivElement>(null)
  useEffect(() => {
    // Newer browsers answer with a promise, which an effect must not return.
    void box.current?.scrollIntoView?.({ block: 'nearest' })
  }, [])
  return (
    <div ref={box} id={id} className="flex scroll-my-3 flex-col gap-1.5 px-4 py-2 text-sm">
      <p className="font-semibold text-text">{title}</p>
      <ul className="flex list-disc flex-col gap-1 pl-5 text-text-2 marker:text-text-3">
        {children}
      </ul>
    </div>
  )
}
