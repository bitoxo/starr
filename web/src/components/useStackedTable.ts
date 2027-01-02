import { DESKTOP, useMediaQuery } from '@/components/shell/useSidebar'

/** Below it the rows of a `DataTable` are cards. */
const TABLE = '(min-width: 48rem)'

/**
 * Whether a table stands between its cards and `from`, where all its columns fit: in between, a page
 * puts some of them below the first one (`Column.stacked`).
 */
export function useStackedTable(from = DESKTOP): boolean {
  const isTable = useMediaQuery(TABLE)
  const fits = useMediaQuery(from)
  return isTable && !fits
}
