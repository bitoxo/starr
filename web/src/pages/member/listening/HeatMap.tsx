import { type PointerEvent, type ReactNode, useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'

import { step } from '@/lib/listening'
import { useRovingFocus } from '@/lib/roving'
import { cn } from '@/lib/utils'

const FILL = ['bg-night-2', 'bg-data-1', 'bg-data-2', 'bg-data-3', 'bg-data-4'] as const

/**
 * Time in rows and columns, the more the brighter. One table for everybody: a grid that is one tab
 * stop and moves with the arrow keys, each cell with its value, which is shown on hover, focus and
 * tap.
 */
export function HeatMap({
  label,
  columns,
  rows,
  most,
  value,
  tip,
  foot,
  headClass,
  cellClass,
}: {
  label: string
  /** Their names for screen readers; `foot` shows them. */
  columns: string[]
  /** `ms`: one amount per column. */
  rows: { key: string | number; head: ReactNode; ms: number[] }[]
  /** The largest amount. */
  most: number
  /** An amount in words. */
  value: (ms: number) => string
  /** What is shown of one cell: where it is, and its value. */
  tip: (row: number, column: number) => { title: string; text: string }
  /** The cells under the columns. */
  foot: ReactNode
  /** The width of the rows' names. */
  headClass: string
  /** The height of a cell. */
  cellClass: string
}) {
  const { t } = useTranslation('member')
  const roving = useRovingFocus<HTMLTableCellElement>(rows.length * columns.length, { grid: true })
  const [shown, setShown] = useState<number | null>(null)
  const grid = useRef<HTMLTableElement>(null)
  // A tap may leave the focus where it was, so there is no blur to wait for.
  useEffect(() => {
    if (shown === null) return
    const outside = (event: Event) => {
      if (event.target instanceof Node && !grid.current?.contains(event.target)) setShown(null)
    }
    document.addEventListener('pointerdown', outside)
    return () => document.removeEventListener('pointerdown', outside)
  }, [shown])

  /**
   * Over the middle of its cell, as far as it stays over the chart. Before, it ends with its cell:
   * on the other side it could stick out and widen the page.
   */
  const keepInside = (label: HTMLElement | null) => {
    const chart = grid.current?.getBoundingClientRect()
    const cell = label?.parentElement?.getBoundingClientRect()
    if (!label || !chart || !cell) return
    label.style.transform = ''
    const { left, width } = label.getBoundingClientRect()
    const middle = (cell.left + cell.right - width) / 2
    const start = Math.max(chart.left, Math.min(middle, chart.right - width))
    label.style.transform = `translateX(${start - left}px)`
  }

  /** Follows a mouse, and a finger that slides over the chart. */
  const point = (event: PointerEvent) => {
    const under = document.elementFromPoint?.(event.clientX, event.clientY) ?? event.target
    const cell = (under as HTMLElement).closest<HTMLElement>('[data-cell]')?.dataset.cell
    if (cell !== undefined) setShown(Number(cell))
  }

  return (
    <>
      <table
        ref={grid}
        role="grid"
        aria-label={label}
        onKeyDown={(event) => {
          if (event.key === 'Escape') setShown(null)
          roving.onKeyDown(event)
        }}
        onPointerDown={point}
        onPointerMove={point}
        onPointerLeave={(event) => event.pointerType === 'mouse' && setShown(null)}
        onPointerCancel={() => setShown(null)}
        onBlur={() => setShown(null)}
        className="-mx-0.5 w-full table-fixed touch-pan-y border-separate border-spacing-0.5"
      >
        <thead>
          <tr>
            <td className={headClass} />
            {columns.map((name) => (
              <th key={name} scope="col" className="h-0 p-0">
                <span className="sr-only">{name}</span>
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {rows.map(({ key, head, ms: amounts }, row) => (
            <tr key={key}>
              <th scope="row" className="p-0 text-left text-sm font-normal text-text-2">
                {head}
              </th>
              {amounts.map((ms, column) => {
                const index = row * columns.length + column
                const item = roving.itemProps(index)
                const told = shown === index ? tip(row, column) : null
                return (
                  <td
                    key={column}
                    {...item}
                    role="gridcell"
                    data-cell={index}
                    onFocus={() => {
                      item.onFocus()
                      setShown(index)
                    }}
                    className={cn(
                      'relative rounded-[3px] p-0',
                      cellClass,
                      FILL[step(ms, most)],
                      told && 'ring-2 ring-text',
                    )}
                  >
                    <span className="sr-only">{value(ms)}</span>
                    {told && (
                      <span
                        aria-hidden
                        ref={keepInside}
                        className="pointer-events-none absolute right-0 bottom-full z-10 mb-2 flex w-max max-w-64 flex-col rounded-control border border-line bg-night-2 px-3 py-2 text-sm break-words text-text-2"
                      >
                        <span className="font-semibold text-text">{told.title}</span>
                        {told.text}
                      </span>
                    )}
                  </td>
                )
              })}
            </tr>
          ))}
        </tbody>
        <tfoot aria-hidden>
          <tr>
            <td />
            {foot}
          </tr>
        </tfoot>
      </table>
      <div aria-hidden className="mt-auto flex items-center gap-0.5 text-sm text-text-2">
        <span className="mr-1.5">{t('listening.figures.less')}</span>
        {FILL.map((fill) => (
          <span key={fill} className={cn('h-2.5 w-4.5 rounded-[2px]', fill)} />
        ))}
        <span className="ml-1.5">{t('listening.figures.more')}</span>
      </div>
    </>
  )
}
