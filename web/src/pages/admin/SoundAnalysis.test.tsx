import { fireEvent, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import type { AudioAnalysis } from '@/api/audioAnalysis'
import { timeZone } from '@/api/plays'
import { fail, ok, renderWithProviders } from '@/test/render'

import { SoundAnalysis } from './SoundAnalysis'

const api = vi.hoisted(() => ({ GET: vi.fn(), PUT: vi.fn() }))
vi.mock('@/api/client', () => ({ api }))
const toast = vi.hoisted(() => Object.assign(vi.fn(), { error: vi.fn() }))
vi.mock('sonner', () => ({ toast }))

const NOW = new Date('2026-12-25T12:00:00Z')
const TRACKS = { total: 7238, measured: 0, waiting: 7238, unreadable: 0, tooLong: 0 }
const OFF: AudioAnalysis = {
  on: false,
  start: '01:00',
  end: '06:00',
  timeZone: null,
  state: 'off',
  opensAt: null,
  closesAt: null,
  problem: null,
  tracks: TRACKS,
}
const ON: AudioAnalysis = {
  ...OFF,
  on: true,
  timeZone: 'Asia/Tokyo',
  state: 'waiting',
  opensAt: '2026-12-26T00:00:00Z',
  closesAt: '2026-12-26T05:00:00Z',
}

function show(analysis: AudioAnalysis) {
  api.GET.mockResolvedValue(ok(analysis))
  api.PUT.mockResolvedValue(ok(analysis))
  renderWithProviders(<SoundAnalysis available />)
}
const toggle = () => screen.findByRole('switch', { name: 'Sound analysis' })
const sent = () => api.PUT.mock.calls[0]?.[1].body

describe('SoundAnalysis', () => {
  beforeEach(() => {
    vi.useFakeTimers({ now: NOW, toFake: ['Date'] })
    for (const mock of [api.GET, api.PUT, toast, toast.error]) mock.mockReset()
  })
  afterEach(() => vi.useRealTimers())

  it('says what it is for and is turned on with the time zone of the browser', async () => {
    show(OFF)
    expect((await toggle()).getAttribute('aria-checked')).toBe('false')
    expect(screen.getByText(/for now, mixes stay as they are/)).toBeTruthy()
    expect(screen.getByText(/keeps only figures and changes no file/)).toBeTruthy()
    expect(screen.getByText(`Time zone: ${timeZone()}`)).toBeTruthy()
    expect(screen.queryByRole('progressbar')).toBeNull()
    api.PUT.mockResolvedValue(ok({ ...ON, timeZone: timeZone() }))
    fireEvent.click(await toggle())
    await waitFor(() => expect(toast).toHaveBeenCalledWith('Sound analysis turned on.'))
    expect(sent()).toEqual({ on: true, start: '01:00', end: '06:00', timeZone: timeZone() })
    expect((await toggle()).getAttribute('aria-checked')).toBe('true')
  })

  it('keeps the time zone when it is turned off or its hours change', async () => {
    show(ON)
    fireEvent.change(await screen.findByLabelText('To'), { target: { value: '07:30' } })
    fireEvent.click(screen.getByRole('button', { name: 'Save hours' }))
    await waitFor(() => expect(toast).toHaveBeenCalledWith('Hours saved.'))
    expect(sent()).toEqual({ on: true, start: '01:00', end: '07:30', timeZone: 'Asia/Tokyo' })
    fireEvent.click(await toggle())
    await waitFor(() => expect(api.PUT).toHaveBeenCalledTimes(2))
    expect(api.PUT.mock.calls[1]?.[1].body).toEqual({
      on: false,
      start: '01:00',
      end: '06:00',
      timeZone: 'Asia/Tokyo',
    })
  })

  it('keeps the focus on what was used, and on the hours once their button is gone', async () => {
    show(ON)
    api.PUT.mockResolvedValue(ok({ ...ON, end: '07:30' }))
    fireEvent.change(await screen.findByLabelText('To'), { target: { value: '07:30' } })
    const button = screen.getByRole('button', { name: 'Save hours' })
    button.focus()
    fireEvent.click(button)
    await waitFor(() => expect(document.activeElement).toBe(screen.getByLabelText('From')))
    expect(screen.queryByRole('button', { name: 'Save hours' })).toBeNull()
    const on = await toggle()
    on.focus()
    fireEvent.click(on)
    await waitFor(() => expect(api.PUT).toHaveBeenCalledTimes(2))
    expect(document.activeElement).toBe(on)
  })

  it('offers to save hours only when they changed, and never a period of no length', async () => {
    show(ON)
    const to = await screen.findByLabelText('To')
    expect(screen.queryByRole('button', { name: 'Save hours' })).toBeNull()
    fireEvent.change(to, { target: { value: '01:00' } })
    const save = screen.getByRole<HTMLButtonElement>('button', { name: 'Save hours' })
    expect(save.disabled).toBe(true)
    expect(screen.getByText("Start and end can't be the same.")).toBeTruthy()
  })

  it.each<[AudioAnalysis['state'], Partial<AudioAnalysis>, RegExp]>([
    ['waiting', {}, /^Next run: .*Dec 26/],
    ['waiting', { opensAt: '2026-12-25T11:59:00Z' }, /^Starts in a few minutes/],
    // Midnight in UTC is nine o'clock in Tokyo.
    ['waiting', {}, / 0?9:00/],
    ['waiting', { problem: 'login' }, /^The music server refuses Starr's login.* Next run: /],
    ['running', {}, /^Running until (2 PM|0?2:00|14:00)/],
    ['stuck', { problem: 'analysis' }, /^Starr's own analysis doesn't start/],
    ['done', {}, /^New and changed tracks are measured by themselves/],
    ['noTracks', {}, /^Starr reads the list of tracks first/],
    ['noServer', {}, /^No music server that hands out its files is chosen/],
    ['stuck', { problem: 'server' }, /^The music server doesn't answer.* every 15 minutes until /],
    ['stuck', { problem: 'login' }, /^The music server refuses Starr's login/],
    ['stuck', { problem: 'disk' }, /^Starr's data directory has too little free space/],
  ])('says in a sentence that it is %s (%o)', async (state, more, sentence) => {
    show({ ...ON, state, ...more })
    expect((await screen.findByRole('status')).textContent).toMatch(sentence)
  })

  it('is turned on with the hours in the fields, in the zone it shows', async () => {
    show({ ...OFF, timeZone: 'Asia/Tokyo' })
    expect(await screen.findByText(`Time zone: ${timeZone()}`)).toBeTruthy()
    fireEvent.change(screen.getByLabelText('From'), { target: { value: '22:00' } })
    fireEvent.click(await toggle())
    await waitFor(() => expect(api.PUT).toHaveBeenCalled())
    expect(sent()).toEqual({ on: true, start: '22:00', end: '06:00', timeZone: timeZone() })
  })

  it('keeps what was typed when saving fails', async () => {
    show(ON)
    api.PUT.mockResolvedValue(fail('unavailable', 500))
    fireEvent.change(await screen.findByLabelText('To'), { target: { value: '07:30' } })
    fireEvent.click(screen.getByRole('button', { name: 'Save hours' }))
    await waitFor(() => expect(toast.error).toHaveBeenCalled())
    expect(screen.getByLabelText<HTMLInputElement>('To').value).toBe('07:30')
  })

  it('without a music server is there only while it is on', async () => {
    api.GET.mockResolvedValue(ok({ ...ON, state: 'noServer' }))
    const { unmount } = renderWithProviders(<SoundAnalysis available={false} />)
    await toggle()
    unmount()
    api.GET.mockClear()
    api.GET.mockResolvedValue(ok(OFF))
    renderWithProviders(<SoundAnalysis available={false} />)
    await waitFor(() => expect(api.GET).toHaveBeenCalled())
    expect(screen.queryByRole('switch')).toBeNull()
  })

  it('keeps the progress in view while it is off', async () => {
    show({ ...OFF, tracks: { ...TRACKS, measured: 10, waiting: 7228 } })
    expect(await screen.findByText('10 of 7,238 tracks measured')).toBeTruthy()
  })

  it('counts what is measured and what is left out', async () => {
    show({
      ...ON,
      tracks: { total: 7238, measured: 3120, waiting: 4111, unreadable: 1, tooLong: 6 },
    })
    expect(await screen.findByText('3,120 of 7,238 tracks measured')).toBeTruthy()
    expect(screen.getByRole('progressbar').getAttribute('aria-valuetext')).toBe('43%')
    expect(screen.getByText(/^1 track can't be measured/)).toBeTruthy()
    expect(screen.getByText(/^6 tracks are too long for these hours/)).toBeTruthy()
  })

  it('stays off and says why when it cannot be turned on', async () => {
    show(OFF)
    api.PUT.mockResolvedValue(fail('audio_analysis.unavailable', 409))
    fireEvent.click(await toggle())
    await waitFor(() =>
      expect(toast.error).toHaveBeenCalledWith(
        'No music server that hands out its files is chosen for music. Choose it under Categories, Music.',
      ),
    )
    expect((await toggle()).getAttribute('aria-checked')).toBe('false')
  })
})
