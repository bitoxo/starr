import { afterEach, describe, expect, it, vi } from 'vitest'

import { uploadFetch } from './upload'

class FakeXhr {
  static last: FakeXhr
  upload: { onprogress?: (e: unknown) => void; onload?: () => void } = {}
  headers: Record<string, string> = {}
  opened: string[] = []
  sent: unknown
  status = 0
  responseText = ''
  onload?: () => void
  onerror?: () => void
  onabort?: () => void
  constructor() {
    FakeXhr.last = this
  }
  open(...args: string[]) {
    this.opened = args
  }
  setRequestHeader(name: string, value: string) {
    this.headers[name] = value
  }
  send(body: unknown) {
    this.sent = body
  }
  abort() {
    this.onabort?.()
  }
}

const start = (signal?: AbortSignal) => {
  vi.stubGlobal('XMLHttpRequest', FakeXhr)
  const file = new Blob(['abc'])
  const progress: number[] = []
  const request = new Request('http://starr.test/upload', {
    method: 'POST',
    headers: { 'Content-Type': 'application/octet-stream' },
    signal,
  })
  const answer = uploadFetch(file, (sent) => progress.push(sent))(request)
  return { file, progress, answer, xhr: FakeXhr.last }
}

afterEach(() => vi.unstubAllGlobals())

describe('uploadFetch', () => {
  it('sends the file as it is, tells how far it is, and answers like fetch', async () => {
    const { file, progress, answer, xhr } = start()
    expect(xhr.opened).toEqual(['POST', 'http://starr.test/upload'])
    expect(xhr.headers).toEqual({ 'content-type': 'application/octet-stream' })
    expect(xhr.sent).toBe(file)
    xhr.upload.onprogress?.({ lengthComputable: true, loaded: 1, total: 4 })
    xhr.upload.onprogress?.({ lengthComputable: false, loaded: 2, total: 0 })
    xhr.upload.onload?.()
    expect(progress).toEqual([0.25, 1])
    xhr.status = 422
    xhr.responseText = '{"code":"plays.import_empty"}'
    xhr.onload?.()
    const response = await answer
    expect(response.status).toBe(422)
    expect(await response.json()).toEqual({ code: 'plays.import_empty' })
  })

  it('fails like fetch when the connection breaks', async () => {
    const { answer, xhr } = start()
    xhr.onerror?.()
    await expect(answer).rejects.toBeInstanceOf(TypeError)
  })

  it('ends with the signal, also one aborted before', async () => {
    const controller = new AbortController()
    const { answer } = start(controller.signal)
    controller.abort()
    await expect(answer).rejects.toHaveProperty('name', 'AbortError')
    await expect(start(AbortSignal.abort()).answer).rejects.toHaveProperty('name', 'AbortError')
  })
})
