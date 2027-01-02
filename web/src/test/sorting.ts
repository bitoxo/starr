import type { AdminRequestDetail, WishlistReport } from '@/api/requests'
import type { AlbumCorrection, AlbumQuestion, SorterDecision, SorterDelivery } from '@/api/sorting'

/** Fixtures of what the sorter decided about album 5; days are of November 2026. */

export const day = (n: number, hour = 12) =>
  `2026-11-${String(n).padStart(2, '0')}T${String(hour).padStart(2, '0')}:00:00Z`

export const EDITION = { id: 'e-2017', date: '2017-03-03', tracks: 12, fit: 12 }

export function decision(
  kind: SorterDecision['kind'],
  at: string,
  patch: Partial<SorterDecision> = {},
): SorterDecision {
  return { at, kind, files: 12, edition: EDITION, ...patch }
}

export function delivery(
  number: number,
  at: string,
  patch: Partial<SorterDelivery> = {},
): SorterDelivery {
  return {
    acquisitionId: 5,
    delivery: number,
    service: 'Service A',
    broughtAt: at,
    settledAt: patch.decisions?.at(-1)?.at ?? at,
    delivered: { count: 1, own: false, files: [file()] },
    place: 'music',
    decisions: [],
    ...patch,
  }
}

type Delivered = NonNullable<SorterDelivery['delivered']>
export function file(patch: Partial<Delivered['files'][number]> = {}): Delivered['files'][number] {
  return {
    path: '01 - One.flac',
    format: 'flac',
    lengthMs: 180_000,
    whole: true,
    audio: 'aa',
    ...patch,
  }
}

export function correction(
  kind: string,
  at: string,
  patch: Partial<AlbumCorrection> = {},
): AlbumCorrection {
  return {
    acquisitionId: 5,
    id: '1',
    kind,
    by: 'mira',
    at,
    state: 'done',
    kept: { count: 0, first: [] },
    ...patch,
  }
}

export function detail(
  deliveries: SorterDelivery[],
  corrections: AlbumCorrection[] = [],
  files: AdminRequestDetail['files'] = [],
  report?: WishlistReport | null,
  asked?: AlbumQuestion,
): AdminRequestDetail {
  return {
    request: {},
    events: [],
    deliveries,
    corrections,
    files,
    reports: report ? [{ acquisitionId: 5, report, question: asked }] : [],
  } as unknown as AdminRequestDetail
}

/** What the sorter asks about album 5: ten of twelve tracks came from a service. */
export function question(patch: Partial<AlbumQuestion> = {}): AlbumQuestion {
  return {
    acquisitionId: 5,
    requestId: 9,
    artist: 'The Placeholders',
    title: 'Night Bus',
    code: 'not_all_fit',
    needs: 'answer',
    message: 'raw words',
    available: false,
    delivery: 3,
    service: 'Service A',
    came: 'brought',
    searching: false,
    retry: false,
    answer: {
      question: 'q1',
      edition: {
        id: 'e-2017',
        date: '2017',
        tracks: 12,
        fit: 10,
        left: 1,
        missing: { count: 2, first: ['11 Eleven', '12 Twelve'] },
      },
      editions: 2,
    },
    ...patch,
  }
}
