import { afterEach, describe, expect, it, vi } from 'vitest'

import { copyText, selectText } from './copy'

/** What a browser puts on the clipboard for `execCommand('copy')`, with the selection at that time. */
function oldCopy(answer = true) {
  const got = { text: '', selected: '', focus: null as Element | null }
  const execCommand = vi.fn(() => {
    const event = new Event('copy', { bubbles: true, cancelable: true })
    Object.assign(event, {
      clipboardData: { setData: (_: string, text: string) => (got.text = text) },
    })
    got.selected = getSelection()?.toString() ?? ''
    got.focus = document.activeElement
    if (answer) document.dispatchEvent(event)
    return answer
  })
  Object.assign(document, { execCommand })
  return got
}

afterEach(() => {
  vi.unstubAllGlobals()
  Reflect.deleteProperty(document, 'execCommand')
  document.body.replaceChildren()
})

describe('copyText', () => {
  it('uses the clipboard of the browser', async () => {
    const writeText = vi.fn().mockResolvedValue(undefined)
    vi.stubGlobal('navigator', { clipboard: { writeText } })
    expect(await copyText('a link')).toBe(true)
    expect(writeText).toHaveBeenCalledWith('a link')
  })

  it('copies over plain HTTP, where there is no clipboard, and leaves focus and page alone', async () => {
    vi.stubGlobal('navigator', {})
    const got = oldCopy()
    const button = document.createElement('button')
    document.body.append(button)
    button.focus()
    expect(await copyText('one\ntwo\n')).toBe(true)
    expect(got).toEqual({ text: 'one\ntwo\n', selected: 'one\ntwo\n', focus: button })
    expect(document.activeElement).toBe(button)
    expect(document.body.children).toHaveLength(1)
  })

  it('tries the same when the clipboard refuses', async () => {
    vi.stubGlobal('navigator', { clipboard: { writeText: () => Promise.reject(new Error('no')) } })
    const got = oldCopy()
    expect(await copyText('a link')).toBe(true)
    expect(got.text).toBe('a link')
  })

  it('says when nothing worked', async () => {
    vi.stubGlobal('navigator', {})
    // jsdom has no execCommand at all.
    expect(await copyText('a link')).toBe(false)
    oldCopy(false)
    expect(await copyText('a link')).toBe(false)
    expect(document.body.children).toHaveLength(0)
  })
})

describe('selectText', () => {
  it('selects only the text itself, or all of the element', () => {
    const div = document.createElement('div')
    div.innerHTML = '<a>https://kino.example.org<span>(opens in a new tab)</span></a>'
    document.body.append(div)
    selectText(div, 'https://kino.example.org')
    expect(getSelection()?.toString()).toBe('https://kino.example.org')
    selectText(div)
    expect(getSelection()?.toString()).toBe('https://kino.example.org(opens in a new tab)')
  })
})
