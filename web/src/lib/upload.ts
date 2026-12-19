/**
 * A `fetch` for one upload that tells how much of `body` was sent (0–1), which the browser's own
 * cannot. Pass it to a call of the typed client; aborting that call's signal ends the upload.
 */
export function uploadFetch(body: Blob, onProgress: (fraction: number) => void) {
  return (request: Request) =>
    new Promise<Response>((resolve, reject) => {
      const xhr = new XMLHttpRequest()
      const aborted = () => reject(new DOMException('The upload was ended.', 'AbortError'))
      if (request.signal.aborted) {
        aborted()
        return
      }
      xhr.open(request.method, request.url)
      request.headers.forEach((value, name) => xhr.setRequestHeader(name, value))
      xhr.upload.onprogress = (event) => {
        if (event.lengthComputable) onProgress(event.loaded / event.total)
      }
      xhr.upload.onload = () => onProgress(1)
      xhr.onload = () => resolve(new Response(xhr.responseText || null, { status: xhr.status }))
      xhr.onerror = () => reject(new TypeError('The upload broke off.'))
      xhr.onabort = aborted
      request.signal.addEventListener('abort', () => xhr.abort())
      xhr.send(body)
    })
}
