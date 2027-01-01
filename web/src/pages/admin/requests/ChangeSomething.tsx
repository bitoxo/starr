import { ChevronRightIcon, type LucideIcon } from 'lucide-react'
import { useTranslation } from 'react-i18next'

import { Fold } from './Fold'

/** Something an admin can do to a request, and what comes of it. */
export interface Change {
  key: string
  icon: LucideIcon
  name: string
  /** What happens then, before anything does. */
  then: string
  busy?: boolean
  onClick: () => void
}

/** "Change something": closed, since most requests need nothing. Only what is possible now. */
export function ChangeSomething({ changes }: { changes: Change[] }) {
  const { t } = useTranslation('admin')
  if (changes.length === 0) return null
  return (
    <Fold label={t('requests.change.open')}>
      <ul className="flex flex-col divide-y divide-line rounded-card border border-line">
        {changes.map(({ key, icon: Icon, name, then, busy, onClick }) => (
          <li key={key}>
            <button
              type="button"
              aria-disabled={busy || undefined}
              aria-busy={busy || undefined}
              aria-describedby={`change-${key}`}
              aria-label={name}
              onClick={() => !busy && onClick()}
              className="group flex min-h-11 w-full cursor-pointer items-start gap-3 rounded-card px-4 py-3 text-left transition-colors hover:bg-night-1 aria-disabled:cursor-default aria-disabled:opacity-60"
            >
              <Icon aria-hidden className="mt-0.5 size-4 shrink-0 text-text-3" strokeWidth={1.75} />
              <span className="flex min-w-0 flex-1 flex-col gap-0.5">
                <span className="font-semibold break-words text-text">{name}</span>
                <span id={`change-${key}`} className="text-sm break-words text-text-2">
                  {then}
                </span>
              </span>
              <ChevronRightIcon
                aria-hidden
                className="mt-0.5 size-4 shrink-0 text-text-3 transition-colors group-hover:text-text"
              />
            </button>
          </li>
        ))}
      </ul>
    </Fold>
  )
}
