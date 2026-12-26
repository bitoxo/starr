import { CopyButton } from '@/components/CopyButton'

/** A value to copy into another program, in a `<dl>`: its name, the value and a hint. */
export function Secret({
  name,
  value,
  copy,
  hint,
}: {
  name: string
  value: string
  copy: string
  hint: string
}) {
  return (
    <div className="flex flex-col gap-0.5">
      <dt className="text-sm font-medium text-text-2">{name}</dt>
      <dd className="flex flex-wrap items-center gap-x-1">
        <span className="type-data min-w-0 flex-1 text-base break-all text-text select-all">
          {value}
        </span>
        <CopyButton value={value} label={copy} />
      </dd>
      <dd className="text-sm text-text-2">{hint}</dd>
    </div>
  )
}
