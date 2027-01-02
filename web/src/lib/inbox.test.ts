import { describe, expect, it } from 'vitest'

import type { AttentionItem } from '@/api/attention'
import { question } from '@/test/sorting'

import {
  type Line,
  answersOf,
  askedKey,
  collectedAnswer,
  countAnswers,
  lineOf,
  movesFiles,
  nextAfter,
  placeOf,
} from './inbox'

const LOOKS = true

function item(kind: AttentionItem['kind'], patch: Partial<AttentionItem> = {}): AttentionItem {
  return { id: kind, kind, section: 'fix', redacted: false, ...patch }
}
const asked = (patch: Parameters<typeof question>[0] = {}) =>
  item('album_question', { section: 'decide', albumQuestion: question(patch) })
const EDITION = { id: 'e', tracks: 12, fit: 12, left: 0 }

const NO_TRACK = { count: 0, first: [] }

describe('what is collected', () => {
  it('takes only what costs nothing that is there', () => {
    expect(collectedAnswer(question(), LOOKS)).toBe('take')
    expect(
      collectedAnswer(
        question({
          answer: {
            question: 'q',
            edition: { ...EDITION, fit: 3, missing: NO_TRACK },
            editions: 1,
          },
        }),
        LOOKS,
      ),
    ).toBe('again')
    // Other files for an album that is there: back they go, what it has stays.
    expect(collectedAnswer(question({ available: true, answer: undefined }), LOOKS)).toBe('again')
    // Taking them would move files of the music folder.
    expect(collectedAnswer(question({ available: true }), LOOKS)).toBeNull()
    const old = question({
      code: 'unknown_files',
      answer: { question: 'q', editions: 1, oldFiles: 8 },
    })
    expect(collectedAnswer(old, LOOKS)).toBeNull()
    expect(movesFiles(old)).toBe(true)
  })

  it('leaves out files of the admin, old files Starr cannot replace, and faults outside of it', () => {
    expect(collectedAnswer(question({ came: 'own' }), LOOKS)).toBeNull()
    expect(
      collectedAnswer(question({ code: 'already_there', answer: undefined }), LOOKS),
    ).toBeNull()
    expect(collectedAnswer(question({ needs: 'rename_file' }), LOOKS)).toBeNull()
    // Nobody would look: the admin has to bring files.
    expect(collectedAnswer(question({ answer: undefined }), false)).toBeNull()
  })
})

describe('the place of an entry', () => {
  it('goes by what the admin has to do', () => {
    const place = (i: AttentionItem) => placeOf(i, LOOKS)
    expect(place(asked())).toBe('suggested')
    expect(place(asked({ came: 'own' }))).toBe('yours')
    expect(place(asked({ needs: 'add_edition' }))).toBe('stuck')
    expect(place(item('approval', { section: 'decide' }))).toBe('approve')
    expect(place(item('albums_matched', { section: 'decide' }))).toBe('yours')
    expect(place(item('album_suggested', { section: 'decide' }))).toBe('yours')
    expect(place(item('failed'))).toBe('stuck')
    expect(place(item('held', { section: 'paused' }))).toBe('paused')
    expect(place(item('setup', { section: 'setup' }))).toBe('setup')
    expect(place(item('own_service_failed', { settlesItself: true }))).toBe('quiet')
  })
})

describe('the lines', () => {
  const entry = asked()
  const key = askedKey(question(), LOOKS)
  const line = (patch: object = {}, known = [key]) =>
    lineOf(entry, LOOKS, new Set(known), { [key]: patch }) as Line

  it('is ticked if it was there when the admin came, and not if it came in later', () => {
    expect(line()).toMatchObject({ on: true, fresh: false, answer: 'take' })
    expect(line({}, [])).toMatchObject({ on: false, fresh: true })
    expect(line({ on: true }, [])).toMatchObject({ on: true })
  })

  it('belongs to the question: another one starts anew', () => {
    const other = asked({
      answer: { question: 'q2', edition: { ...EDITION, fit: 10, missing: NO_TRACK }, editions: 1 },
    })
    const picks = { [key]: { answer: 'again' as const, on: true } }
    expect(lineOf(other, LOOKS, new Set([key]), picks)).toMatchObject({ answer: 'take', on: false })
    // Starr suggests something else for the same files by now.
    const unsure = asked({
      answer: { question: 'q1', edition: { ...EDITION, fit: 2, missing: NO_TRACK }, editions: 1 },
    })
    expect(askedKey(unsure.albumQuestion!, true)).not.toBe(askedKey(unsure.albumQuestion!, false))
  })

  it('sends what was chosen, and only what is ticked', () => {
    const lines = [
      line(),
      line({ answer: 'again' }),
      line({ edition: { id: 'e-other', tracks: 12, missing: { count: 0, first: [] } } }),
      line({ on: false }),
    ]
    expect(answersOf(lines)).toEqual([
      { answer: 'take', acquisitionId: 5, question: 'q1', edition: 'e-2017' },
      { answer: 'again', acquisitionId: 5, delivery: 3 },
      { answer: 'take', acquisitionId: 5, question: 'q1', edition: 'e-other' },
    ])
    expect(countAnswers(lines)).toEqual({ take: 2, again: 1, back: 0 })
  })

  it('counts apart what only goes back', () => {
    const there = asked({ available: true, answer: undefined })
    const back = lineOf(there, LOOKS, new Set([askedKey(there.albumQuestion!, LOOKS)]), {})
    expect(countAnswers([back!])).toEqual({ take: 0, again: 0, back: 1 })
  })
})

it('moves on to the next entry, then to the one before', () => {
  const list = ['a', 'b', 'c'].map((id) => item('failed', { id }))
  expect(nextAfter(list, 'a')).toBe('b')
  expect(nextAfter(list, 'c')).toBe('b')
  expect(nextAfter(list, 'a', new Set(['a', 'b']))).toBe('c')
  expect(nextAfter(list, 'c', new Set(['b', 'c']))).toBe('a')
  expect(nextAfter([item('failed')], 'failed')).toBeNull()
})
