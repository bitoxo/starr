import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import { ONE_PRESS, pressGuard, pressSubject } from './pressGuard'

const SPOT = { clientX: 500, clientY: 300, detail: 1 }
const KEYBOARD = { clientX: 0, clientY: 0, detail: 0 }

describe('pressGuard', () => {
  let guard: ReturnType<typeof pressGuard>
  beforeEach(() => {
    vi.useFakeTimers()
    document.body.innerHTML = `
      <ul>
        <li><button id="a"><svg></svg></button></li>
        <li><button id="b"></button></li>
        <li><button id="c"></button></li>
      </ul>`
    guard = pressGuard()
    for (const id of ['a', 'b', 'c']) place(id, 290)
  })
  afterEach(() => {
    document.body.innerHTML = ''
    vi.useRealTimers()
  })

  const el = (id: string) => document.getElementById(id) as HTMLElement
  /** Whether the press reaches what it lands on. */
  const press = (target: Element, at: Partial<MouseEvent> = SPOT) => {
    const event = {
      isTrusted: true,
      ...SPOT,
      ...at,
      target,
      preventDefault: vi.fn(),
      stopImmediatePropagation: vi.fn(),
    }
    guard.onClick(event)
    expect(event.preventDefault.mock.calls.length).toBe(
      event.stopImmediatePropagation.mock.calls.length,
    )
    return event.preventDefault.mock.calls.length === 0
  }
  /** Whether the key reaches the page. */
  const key = (name: string, { repeat = false, on = document.body as EventTarget } = {}) => {
    const preventDefault = vi.fn()
    const stopImmediatePropagation = vi.fn()
    guard.onKeyDown({ key: name, repeat, target: on, preventDefault, stopImmediatePropagation })
    return preventDefault.mock.calls.length === 0
  }
  const place = (id: string, top: number) =>
    vi.spyOn(el(id), 'getBoundingClientRect').mockReturnValue(new DOMRect(450, top, 100, 32))
  const wait = (ms: number) => vi.advanceTimersByTimeAsync(ms)
  const close = (id: string) => el(id).closest('li')?.setAttribute('inert', '')
  const remove = (id: string) => el(id).closest('li')?.remove()

  it.each([
    ['fades out', close],
    ['is gone at once', remove],
  ])('drops the second press of a double click when the first row %s', async (_, go) => {
    expect(press(el('a').firstElementChild as Element)).toBe(true)
    await wait(50)
    go('a')
    await wait(150)
    expect(press(el('b'), { clientX: 510, clientY: 290 })).toBe(false)
  })

  it('goes on while the presses do, then lets the next one through', async () => {
    press(el('a'))
    remove('a')
    for (let i = 0; i < 4; i++) {
      await wait(400)
      expect(press(el('b'))).toBe(false)
    }
    await wait(550)
    expect(press(el('b'))).toBe(true)
  })

  it('counts from when the row went, if the answer took its time', async () => {
    press(el('a'))
    await wait(2000)
    remove('a')
    await wait(300)
    expect(press(el('b'))).toBe(false)
    await wait(550)
    expect(press(el('b'))).toBe(true)
  })

  it('takes the next press on purpose as soon as the row after it stands there', async () => {
    press(el('a'))
    await wait(250)
    close('a')
    await wait(350)
    expect(press(el('b'))).toBe(true)
  })

  it('takes a press elsewhere at once', async () => {
    press(el('a'))
    remove('a')
    await wait(100)
    expect(press(el('c'), { clientY: 380 })).toBe(true)
  })

  it('leaves presses alone while the first control is still there', async () => {
    press(el('a'))
    await wait(100)
    expect(press(el('a'))).toBe(true)
    // A menu that opened under the pointer.
    expect(press(el('b'))).toBe(true)
  })

  it('takes one press of a control that asks for it, also before the page has changed', async () => {
    for (const [name, value] of Object.entries(ONE_PRESS)) el('a').setAttribute(name, value)
    expect(press(el('a'))).toBe(true)
    expect(press(el('a'))).toBe(false)
    await wait(200)
    expect(press(el('a'), KEYBOARD)).toBe(false)
    await wait(550)
    expect(press(el('a'))).toBe(true)
  })

  it('drops a second Enter after the focus moved on', async () => {
    press(el('a'), KEYBOARD)
    remove('a')
    await wait(200)
    key('Enter')
    expect(press(el('b'), KEYBOARD)).toBe(false)
    await wait(550)
    key('Enter')
    expect(press(el('b'), KEYBOARD)).toBe(true)
  })

  it('drops a key held down once the focus has moved on, however long', async () => {
    expect(key('Enter', { on: el('a') })).toBe(true)
    press(el('a'), KEYBOARD)
    // "Show more", a counter: the same control may repeat.
    expect(key('Enter', { on: el('a'), repeat: true })).toBe(true)
    await wait(1500)
    expect(key('Enter', { on: el('b'), repeat: true })).toBe(false)
    expect(key('ArrowDown', { on: el('b'), repeat: true })).toBe(true)
    expect(key('Enter', { on: el('b') })).toBe(true)
  })

  it('takes a held key once on a control that asks for one press, also after a long delay', async () => {
    for (const [name, value] of Object.entries(ONE_PRESS)) el('a').setAttribute(name, value)
    key('Enter', { on: el('a') })
    press(el('a'), KEYBOARD)
    for (const delay of [900, 33, 33]) {
      await wait(delay)
      key('Enter', { on: el('a'), repeat: true })
      expect(press(el('a'), KEYBOARD)).toBe(false)
    }
  })

  it('takes a second press on a label, whose first one the browser passed on to its box', async () => {
    place('a', 400)
    press(el('a'))
    await wait(150)
    expect(press(el('b'))).toBe(true)
  })

  it('drops the second press when the row has changed places with the next one', async () => {
    press(el('a'))
    await wait(150)
    place('a', 370)
    expect(press(el('b'))).toBe(false)
    await wait(550)
    expect(press(el('b'))).toBe(true)
  })

  it('takes a later key on its own, also when it is held for long', async () => {
    press(el('a'), KEYBOARD)
    remove('a')
    await wait(5000)
    key(' ')
    await wait(400)
    key(' ', { repeat: true })
    expect(press(el('b'), KEYBOARD)).toBe(true)
  })

  it.each([
    ['role', 'dialog'],
    ['role', 'menu'],
    ['data-slot', 'dialog-overlay'],
    ['data-slot', 'confirm-veil'],
  ])('drops a second press through a layer that is closing: %s=%s', async (name, value) => {
    const layer = el('a').closest('li') as Element
    layer.setAttribute(name, value)
    layer.setAttribute('data-state', 'open')
    press(el('a'))
    await wait(50)
    layer.setAttribute('data-state', 'closed')
    expect(press(el('b'))).toBe(false)
  })

  it('tells the same button apart once it is about something else', async () => {
    const about = (subject: string) => {
      for (const [name, value] of Object.entries(pressSubject(subject)))
        el('a').closest('li')?.setAttribute(name, value)
    }
    about('first')
    press(el('a'))
    await wait(50)
    about('second')
    await wait(150)
    expect(press(el('a'))).toBe(false)
    await wait(550)
    expect(press(el('a'))).toBe(true)
  })

  it('takes a key at once after the user moved the focus', async () => {
    press(el('a'), KEYBOARD)
    remove('a')
    await wait(100)
    key('Tab')
    key(' ')
    expect(press(el('b'), KEYBOARD)).toBe(true)
  })

  it('never drops what the page presses itself', async () => {
    press(el('a'))
    remove('a')
    await wait(10)
    expect(press(el('b'), { ...KEYBOARD, isTrusted: false })).toBe(true)
  })
})
