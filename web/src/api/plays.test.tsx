import { act, renderHook, waitFor } from '@testing-library/react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import type { ReactNode } from 'react'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import { fail, ok } from '@/test/render'

import {
  BROKE_OFF,
  MAX_UPLOAD_BYTES,
  useHasListening,
  useHistoryUpload,
  usePlayImport,
} from './plays'

const api = vi.hoisted(() => ({ GET: vi.fn(), POST: vi.fn() }))
vi.mock('@/api/client', () => ({ api }))

const file = () => new File(['x'], 'history.zip')
const importIs = (state: string | null) =>
  ok({ import: state && { id: 1, state, source: 'spotify' } })

function hook<T>(use: () => T) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  const wrapper = ({ children }: { children: ReactNode }) => (
    <QueryClientProvider client={client}>{children}</QueryClientProvider>
  )
  return { client, ...renderHook(use, { wrapper }) }
}

beforeEach(() => {
  api.GET.mockReset().mockResolvedValue(importIs(null))
  api.POST.mockReset()
})

describe('useHistoryUpload', () => {
  it('refuses a file over 1 GiB without sending it', async () => {
    const big = file()
    Object.defineProperty(big, 'size', { value: MAX_UPLOAD_BYTES + 1 })
    const { result } = hook(useHistoryUpload)
    act(() => result.current.start([big]))
    await waitFor(() =>
      expect(result.current.upload).toEqual({ phase: 'refused', code: 'plays.import_too_large' }),
    )
    expect(api.POST).not.toHaveBeenCalled()
  })

  it('asks first whether another import is under way', async () => {
    api.GET.mockResolvedValue(importIs('running'))
    const { result } = hook(useHistoryUpload)
    act(() => result.current.start([file()]))
    await waitFor(() =>
      expect(result.current.upload).toEqual({ phase: 'refused', code: 'plays.import_under_way' }),
    )
    expect(api.POST).not.toHaveBeenCalled()
  })

  it('sends a ZIP as it is and loose files one after the other', async () => {
    api.POST.mockResolvedValue(ok({ id: 7, state: 'checked', source: 'spotify' }))
    const { result } = hook(useHistoryUpload)
    const zip = file()
    act(() => result.current.start([zip]))
    await waitFor(() => expect(result.current.upload.phase).toBe('idle'))
    expect(api.POST.mock.calls[0]?.[1].body).toBe(zip)
    act(() => result.current.start([new File(['[1]'], 'a.json'), new File(['[2]'], 'b.json')]))
    await waitFor(() => expect(api.POST).toHaveBeenCalledTimes(2))
    expect(api.POST.mock.calls[1]?.[1].body.size).toBe(6)
    await waitFor(() => expect(result.current.upload.phase).toBe('idle'))
  })

  it('tells a refusal by its code, and looks for the reason after a broken connection', async () => {
    const { result } = hook(useHistoryUpload)
    api.POST.mockResolvedValue(fail('plays.import_wrong_package', 422))
    act(() => result.current.start([file()]))
    await waitFor(() =>
      expect(result.current.upload).toEqual({
        phase: 'refused',
        code: 'plays.import_wrong_package',
      }),
    )
    act(() => result.current.reset())
    expect(result.current.upload).toEqual({ phase: 'idle' })

    api.POST.mockRejectedValue(new TypeError('Failed to fetch'))
    act(() => result.current.start([file()]))
    await waitFor(() =>
      expect(result.current.upload).toEqual({ phase: 'refused', code: BROKE_OFF }),
    )
    // An import began elsewhere in the meantime: that is why.
    api.GET.mockResolvedValueOnce(importIs(null)).mockResolvedValue(importIs('waiting'))
    act(() => result.current.start([file()]))
    await waitFor(() =>
      expect(result.current.upload).toEqual({ phase: 'refused', code: 'plays.import_under_way' }),
    )
  })

  it('finds the checked file when the answer got lost', async () => {
    const { result } = hook(useHistoryUpload)
    const checked = (id: number) => ok({ import: { id, state: 'checked', source: 'spotify' } })
    for (const lost of [
      () => Promise.reject(new TypeError('Failed to fetch')),
      // A proxy that gave up answers with a page of its own.
      () => Promise.resolve(fail('unavailable', 504)),
    ]) {
      api.POST.mockImplementation(lost)
      api.GET.mockResolvedValueOnce(checked(3)).mockResolvedValue(checked(4))
      act(() => result.current.start([file()]))
      await waitFor(() => expect(api.GET).toHaveBeenCalledTimes(2))
      await waitFor(() => expect(result.current.upload).toEqual({ phase: 'idle' }))
      api.GET.mockClear()
    }
    // The upload from before is no success.
    api.GET.mockResolvedValue(checked(3))
    act(() => result.current.start([file()]))
    await waitFor(() =>
      expect(result.current.upload).toEqual({ phase: 'refused', code: BROKE_OFF }),
    )
  })

  it('ends with cancel, and when the page goes', async () => {
    const signals: AbortSignal[] = []
    api.POST.mockImplementation(
      (_: string, { signal }: { signal: AbortSignal }) =>
        new Promise((_resolve, reject) => {
          signals.push(signal)
          signal.addEventListener('abort', () => reject(signal.reason))
        }),
    )
    const { result, unmount } = hook(useHistoryUpload)
    act(() => result.current.start([file()]))
    await waitFor(() => expect(signals).toHaveLength(1))
    // One at a time.
    act(() => result.current.start([file()]))
    act(() => result.current.cancel())
    await waitFor(() => expect(result.current.upload).toEqual({ phase: 'idle' }))
    expect(signals).toHaveLength(1)
    act(() => result.current.start([file()]))
    await waitFor(() => expect(signals).toHaveLength(2))
    unmount()
    expect(signals[1]?.aborted).toBe(true)
  })
})

describe('usePlayImport', () => {
  it('asks for the totals again once an import has ended', async () => {
    api.GET.mockResolvedValue(importIs('running'))
    const { result, client } = hook(usePlayImport)
    await waitFor(() => expect(result.current.data?.state).toBe('running'))
    const again = vi.spyOn(client, 'invalidateQueries')
    api.GET.mockResolvedValue(importIs('done'))
    await act(() => result.current.refetch())
    expect(again).toHaveBeenCalledWith({ queryKey: ['me', 'plays', 'overview'] })
  })
})

describe('useHasListening', () => {
  const serve = (music: boolean, plays: object) =>
    api.GET.mockImplementation((path: string) =>
      Promise.resolve(
        path === '/api/v1/me/plays' ? ok(plays) : ok([{ category: 'music', enabled: music }]),
      ),
    )

  it.each([
    ['with music', true, { plays: 0, receiving: false }, true],
    ['with a history from before', false, { plays: 3, receiving: false }, true],
    ['while a music server still sends plays', false, { plays: 0, receiving: true }, true],
    ['with neither', false, { plays: 0, receiving: false }, false],
  ])('%s', async (_, music, plays, expected) => {
    serve(music, plays)
    const { result } = hook(useHasListening)
    await waitFor(() => expect(result.current).toBe(expected))
  })

  it('does not take a failed call for a no', async () => {
    api.GET.mockResolvedValue(fail('unavailable', 503))
    const { result, client } = hook(useHasListening)
    await waitFor(() => expect(client.isFetching()).toBe(0))
    expect(result.current).toBeUndefined()
  })
})
