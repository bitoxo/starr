import { fireEvent, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import type { AudioAnalysis } from '@/api/audioAnalysis'
import { timeZone } from '@/api/plays'
import { docsLinks } from '@/test/docs'
import { fail, ok, renderWithProviders } from '@/test/render'

import { type Missing, SoundAnalysis } from './SoundAnalysis'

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
  nightsLeft: null,
}
const ON: AudioAnalysis = {
  ...OFF,
  on: true,
  timeZone: 'Asia/Tokyo',
  state: 'waiting',
  opensAt: '2026-12-26T00:00:00Z',
  closesAt: '2026-12-26T05:00:00Z',
}

function show(analysis: AudioAnalysis, missing: Missing | null = null) {
  api.GET.mockResolvedValue(ok(analysis))
  api.PUT.mockResolvedValue(ok(analysis))
  renderWithProviders(<SoundAnalysis missing={missing} onOpenServices={onOpenServices} />)
}
const onOpenServices = vi.fn()
/** Opens the hours. */
const change = async () =>
  fireEvent.click(await screen.findByRole('button', { name: 'Change the hours' }))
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
    expect(screen.getByText(/similar songs follow each other more often in mixes/)).toBeTruthy()
    expect(screen.getByText(/keeps only figures and changes no file/)).toBeTruthy()
    expect(screen.getByText(/^Every night from 0?1\D*AM to 0?6\D*AM ·/)).toBeTruthy()
    expect(docsLinks()).toEqual(['/plays-and-mixes/#sound-analysis'])
    expect(screen.queryByLabelText('From')).toBeNull()
    expect(screen.queryByRole('progressbar')).toBeNull()
    api.PUT.mockResolvedValue(ok({ ...ON, timeZone: timeZone() }))
    fireEvent.click(await toggle())
    await waitFor(() => expect(toast).toHaveBeenCalledWith('Sound analysis turned on.'))
    expect(sent()).toEqual({ on: true, start: '01:00', end: '06:00', timeZone: timeZone() })
    expect((await toggle()).getAttribute('aria-checked')).toBe('true')
  })

  it('keeps the time zone when it is turned off or its hours change', async () => {
    show(ON)
    await change()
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

  it('keeps the focus on what was used, and follows the hours as they open and close', async () => {
    show(ON)
    await change()
    expect(document.activeElement).toBe(screen.getByLabelText('From'))
    fireEvent.click(screen.getByRole('button', { name: 'Cancel' }))
    expect(document.activeElement).toBe(screen.getByRole('button', { name: 'Change the hours' }))
    await change()
    api.PUT.mockResolvedValue(ok({ ...ON, end: '07:30' }))
    fireEvent.change(await screen.findByLabelText('To'), { target: { value: '07:30' } })
    const button = screen.getByRole('button', { name: 'Save hours' })
    button.focus()
    fireEvent.click(button)
    await waitFor(() =>
      expect(document.activeElement).toBe(screen.getByRole('button', { name: 'Change the hours' })),
    )
    expect(screen.queryByLabelText('From')).toBeNull()
    expect(screen.getByText(/^Every night from 0?1:00\D*AM to 0?7:30/)).toBeTruthy()
    const on = await toggle()
    on.focus()
    fireEvent.click(on)
    await waitFor(() => expect(api.PUT).toHaveBeenCalledTimes(2))
    expect(document.activeElement).toBe(on)
  })

  it('shows the wait only on the control that was used', async () => {
    show(ON)
    await change()
    api.PUT.mockReturnValue(new Promise(() => {}))
    const save = await screen.findByRole('button', { name: 'Save hours' })
    fireEvent.change(screen.getByLabelText('To'), { target: { value: '07:30' } })
    fireEvent.click(save)
    await waitFor(() => expect(save.getAttribute('aria-busy')).toBe('true'))
    const on = await toggle()
    expect(on.getAttribute('aria-busy')).toBeNull()
    fireEvent.click(on)
    expect(api.PUT).toHaveBeenCalledTimes(1)
  })

  it('never saves a period of no length', async () => {
    show(ON)
    await change()
    const to = await screen.findByLabelText('To')
    fireEvent.change(to, { target: { value: '01:00' } })
    const save = screen.getByRole<HTMLButtonElement>('button', { name: 'Save hours' })
    expect(save.disabled).toBe(true)
    expect(screen.getByText("Start and end can't be the same.")).toBeTruthy()
  })

  it.each<[AudioAnalysis['state'], Partial<AudioAnalysis>, RegExp]>([
    ['off', {}, /^$/],
    // Its hours are told anyway.
    ['waiting', {}, /^$/],
    ['waiting', { opensAt: '2026-12-25T11:59:00Z' }, /^Starts in a few minutes/],
    // Midnight in UTC is nine o'clock in Tokyo.
    ['waiting', { problem: 'disk' }, /^Starr's data directory.* Next try: .*Dec 26.* 0?9:00/],
    ['waiting', { problem: 'login' }, /^The music server refuses Starr's login.* Next try: /],
    ['running', {}, /^Running until (2 PM|0?2:00|14:00)/],
    ['stuck', { problem: 'analysis' }, /^Starr's own analysis doesn't start/],
    ['done', {}, /^New and changed tracks are measured by themselves/],
    ['noTracks', {}, /^Starr reads the list of tracks first/],
    ['stuck', { problem: 'server' }, /^The music server doesn't answer.* every 15 minutes until /],
    ['stuck', { problem: 'login' }, /^The music server refuses Starr's login.*Open services$/],
    ['stuck', { problem: 'disk' }, /^Starr's data directory has too little free space/],
  ])('says in a sentence what is news while it is %s (%o)', async (state, more, sentence) => {
    show({ ...ON, state, ...more })
    expect((await screen.findByRole('status')).textContent).toMatch(sentence)
  })

  const HALF = { total: 7238, measured: 3120, waiting: 4118, unreadable: 0, tooLong: 0 }
  it.each<[string, Partial<AudioAnalysis>]>([
    ['3,120 of 7,238 tracks · about 3 more nights', { nightsLeft: 3 }],
    ['3,120 of 7,238 tracks · about 1 more night', { nightsLeft: 1, state: 'running' }],
    ['3,120 of 7,238 tracks · about 3 more days', { nightsLeft: 3, start: '09:00', end: '17:00' }],
    ["3,120 of 7,238 tracks · how long it still takes isn't known yet", {}],
    [
      '0 of 7,238 tracks · how long it takes shows after the first night',
      { tracks: { ...HALF, measured: 0 } },
    ],
    ['3,120 of 7,238 tracks', { problem: 'server', state: 'stuck' }],
    ['3,120 of 7,238 tracks', { state: 'off', on: false }],
  ])('says "%s"', async (text, more) => {
    show({ ...ON, tracks: HALF, ...more })
    expect(await screen.findByText(text)).toBeTruthy()
  })

  it.each([
    ['22:30', '04:00', 'night'],
    ['01:00', '06:00', 'night'],
    ['09:00', '17:00', 'day'],
    ['05:00', '17:00', 'day'],
    ['00:00', '12:00', 'day'],
    ['12:00', '11:00', 'day'],
  ])('calls %s to %s a %s, and names a zone that is not here', async (start, end, what) => {
    show({ ...ON, start, end })
    expect(
      await screen.findByText(new RegExp(`^Every ${what} from .* \\(Asia/Tokyo\\) ·`)),
    ).toBeTruthy()
  })

  it('is turned on with the hours in the fields, in the zone it shows', async () => {
    show({ ...OFF, timeZone: 'Asia/Tokyo' })
    await change()
    expect(await screen.findByText(`Time zone: ${timeZone()}`)).toBeTruthy()
    fireEvent.change(screen.getByLabelText('From'), { target: { value: '22:00' } })
    fireEvent.click(await toggle())
    await waitFor(() => expect(api.PUT).toHaveBeenCalled())
    expect(sent()).toEqual({ on: true, start: '22:00', end: '06:00', timeZone: timeZone() })
  })

  it('keeps what was typed when saving fails', async () => {
    show(ON)
    api.PUT.mockResolvedValue(fail('unavailable', 500))
    await change()
    fireEvent.change(await screen.findByLabelText('To'), { target: { value: '07:30' } })
    fireEvent.click(screen.getByRole('button', { name: 'Save hours' }))
    await waitFor(() => expect(toast.error).toHaveBeenCalled())
    expect(screen.getByLabelText<HTMLInputElement>('To').value).toBe('07:30')
  })

  it.each<[Missing, string, string]>([
    [
      { what: 'connect', names: ['Navidrome'] },
      'It needs a music server that hands out its files. Connect Navidrome first. Open services',
      '/admin/media/services',
    ],
    [
      { what: 'choose', names: ['Music'] },
      'It needs a music server that is chosen for music. Choose Music under “Catalogs and music servers”, “Open in”. Choose the server',
      '/admin/media/categories/music?section=services',
    ],
  ])('stays in view and says what is missing (%o)', async (missing, text, to) => {
    show(OFF, missing)
    const on = (await toggle()) as HTMLButtonElement
    expect(on.getAttribute('aria-disabled')).toBe('true')
    fireEvent.click(on)
    expect(api.PUT).not.toHaveBeenCalled()
    const described = on.getAttribute('aria-describedby')?.split(' ') ?? []
    const note = document.getElementById(described[1] ?? '')
    expect(note?.textContent).toBe(text)
    expect(note?.querySelector('a')?.getAttribute('href')).toBe(to)
  })

  it('without a music server can still be turned off, and keeps the focus then', async () => {
    show({ ...ON, state: 'noServer' }, { what: 'connect', names: ['Navidrome'] })
    const on = (await toggle()) as HTMLButtonElement
    expect(on.getAttribute('aria-disabled')).toBeNull()
    api.PUT.mockResolvedValue(ok(OFF))
    fireEvent.click(on)
    await waitFor(() => expect(on.getAttribute('aria-disabled')).toBe('true'))
    // A browser takes the focus from a disabled button.
    expect(on.disabled).toBe(false)
  })

  it.each<['unreachable' | 'refused', RegExp]>([
    ['unreachable', /^Music isn't reachable/],
    ['refused', /^Music refuses Starr/],
  ])('says once that the server is %s, and can be turned on', async (what, text) => {
    show({ ...ON, state: 'stuck', problem: 'server' }, { what, names: ['Music'], others: false })
    expect((await screen.findByText(text)).textContent).toContain('Open services')
    expect((await screen.findByRole('status')).textContent).toMatch(
      /^Starr tries again every 15 minutes/,
    )
    expect(((await toggle()) as HTMLButtonElement).disabled).toBe(false)
  })

  it('gives no estimate while a server is missing', async () => {
    show(
      { ...ON, tracks: HALF, nightsLeft: 3 },
      { what: 'unreachable', names: ['Music'], others: false },
    )
    expect(await screen.findByText('3,120 of 7,238 tracks')).toBeTruthy()
  })

  it('tells in one line how many are left out, and why on demand', async () => {
    show({ ...ON, tracks: { ...HALF, waiting: 4111, unreadable: 1, tooLong: 6 } })
    expect(await screen.findByText(/^7 tracks are left out/)).toBeTruthy()
    expect(screen.getByRole('progressbar').getAttribute('aria-valuetext')).toBe('43%')
    expect(screen.queryByText(/can't be measured/)).toBeNull()
    const details = screen.getByRole('button', { name: 'Details' })
    fireEvent.click(details)
    expect(details.getAttribute('aria-expanded')).toBe('true')
    expect(screen.getByText(/^1 track can't be measured/)).toBeTruthy()
    expect(screen.getByText(/^6 tracks are too long for these hours/)).toBeTruthy()
  })

  it('stays off and says why when it cannot be turned on', async () => {
    show(OFF)
    api.PUT.mockResolvedValue(fail('audio_analysis.unavailable', 409))
    fireEvent.click(await toggle())
    await waitFor(() =>
      expect(toast.error).toHaveBeenCalledWith(
        'No music server that hands out its files is chosen for music. Choose it under Settings, Music.',
      ),
    )
    expect((await toggle()).getAttribute('aria-checked')).toBe('false')
  })
})
