// @vitest-environment node
import { readFileSync } from 'node:fs'

import { describe, expect, it } from 'vitest'

// What a phone reads when someone puts Starr on the home screen.
const read = (path: string) => readFileSync(new URL(path, import.meta.url))
const html = read('index.html').toString()
const manifest = JSON.parse(read('public/manifest.webmanifest').toString()) as {
  id: string
  start_url: string
  scope: string
  name: string
  short_name: string
  display: string
  theme_color: string
  background_color: string
  icons: { src: string; sizes: string; type: string; purpose: string }[]
}

/** Size and colour type from a PNG's header; `tRNS` makes a palette transparent. */
function png(path: string) {
  const data = read(path)
  expect(data.subarray(1, 4).toString(), path).toBe('PNG')
  const colourType = data.readUInt8(25)
  return {
    sizes: `${data.readUInt32BE(16)}x${data.readUInt32BE(20)}`,
    opaque: colourType !== 4 && colourType !== 6 && !data.includes('tRNS'),
  }
}

describe('Starr on the home screen', () => {
  it('links an opaque icon, the manifest and a fixed name', () => {
    expect(html).toContain('<link rel="apple-touch-icon" href="/apple-touch-icon.png" />')
    expect(png('public/apple-touch-icon.png')).toEqual({ sizes: '180x180', opaque: true })
    // Without the attribute the manifest is fetched without cookies, and a
    // proxy that signs people in before Starr answers with its own page.
    expect(html).toContain(
      '<link rel="manifest" href="/manifest.webmanifest" crossorigin="use-credentials" />',
    )
    // The page title changes with every page, the app's name does not.
    expect(html).toContain('<meta name="apple-mobile-web-app-title" content="Starr" />')
    expect(html).toContain('<meta name="application-name" content="Starr" />')
  })

  it('describes one app at the root', () => {
    expect(manifest).toMatchObject({
      id: '/',
      start_url: '/',
      scope: '/',
      name: 'Starr',
      short_name: 'Starr',
      display: 'standalone',
    })
  })

  it('names icons that exist, opaque and in the size it states', () => {
    for (const { src, sizes, type } of manifest.icons) {
      expect(type).toBe('image/png')
      expect(png(`public${src}`), src).toEqual({ sizes, opaque: true })
    }
    expect(manifest.icons.map(({ sizes, purpose }) => `${purpose} ${sizes}`)).toEqual([
      'any 192x192',
      'any 512x512',
      'maskable 1024x1024',
    ])
  })

  it('takes the page ground from the design tokens', () => {
    const ground = /--color-night-0: (#[0-9a-f]{6});/.exec(read('src/index.css').toString())?.[1]
    expect(ground).toBeDefined()
    expect(manifest.theme_color).toBe(ground)
    expect(manifest.background_color).toBe(ground)
    expect(html).toContain(`<meta name="theme-color" content="${ground}" />`)
  })
})
