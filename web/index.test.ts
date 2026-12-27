// @vitest-environment node
import { globSync, readFileSync } from 'node:fs'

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

// The page reaches below the clock and the home line; the tokens in index.css keep clear of them.
describe('the edges of the screen', () => {
  const sources = globSync('src/**/*.{ts,tsx,css}', { cwd: new URL('.', import.meta.url) })
    .filter((path) => !/\.test\.tsx?$/.test(path))
    .map((path) => ({ path, text: read(path).toString() }))
  const using = (what: RegExp) => sources.filter(({ text }) => what.test(text)).map((s) => s.path)

  it('fills the whole screen and lets people zoom', () => {
    const viewport = /<meta name="viewport" content="([^"]*)"/.exec(html)?.[1] ?? ''
    expect(viewport).toContain('viewport-fit=cover')
    expect(viewport).not.toMatch(/user-scalable|maximum-scale|minimum-scale/)
    // Leaves a strip at the bottom unpainted on current iOS, and is fixed once the icon is added.
    expect(html).not.toContain('apple-mobile-web-app-status-bar-style')
  })

  it('reads the insets in one place', () => {
    expect(sources.length).toBeGreaterThan(100)
    expect(using(/safe-area-inset/)).toEqual(['src/index.css'])
  })

  it('places every layer within the free area', () => {
    // Who uses Radix's own popover, menu or tooltip has to pass the insets on.
    const layers = sources.filter(({ text }) =>
      /<(Popover|DropdownMenu|Tooltip)(Primitive)?\.Content\b/.test(text),
    )
    expect(layers.length).toBeGreaterThan(3)
    expect(
      layers.filter(({ text }) => !text.includes('useEdgePadding(')).map((s) => s.path),
    ).toEqual([])
  })

  it('never measures with the largest viewport, which is wrong in an app on the home screen', () => {
    expect(using(/100vh|\d(lvh|lvb)\b|\b(min-|max-)?h-(screen|lvh)\b/)).toEqual([])
  })
})

// Safari turns the least height of an absolute box with a ratio into a width, even beside
// `w-full`: 588 px on a phone of 390, and the view around it scrolls sideways. jsdom has no layout,
// so this looks at the class names, those that stand in one string.
describe('absolute boxes', () => {
  it('take no height limit beside an aspect ratio', () => {
    const sources = globSync('src/**/*.tsx', { cwd: new URL('.', import.meta.url) }).filter(
      (path) => !path.endsWith('.test.tsx'),
    )
    expect(sources.length).toBeGreaterThan(100)
    const strings = /(['"`])[^'"`\n]*\baspect-[^'"`\n]*\1/g
    const wide = sources.filter((path) =>
      (read(path).toString().match(strings) ?? []).some(
        (names) => /\babsolute\b/.test(names) && /\b(min|max)-h-/.test(names),
      ),
    )
    expect(wide).toEqual([])
  })
})

// Glass is for the phone's header and menu, and for what has their place, and has a solid twin (docs/design, "Glass").
describe('glass', () => {
  const css = read('src/index.css').toString()

  it('is made in one place and used for navigation only', () => {
    const using = globSync('src/**/*.tsx', { cwd: new URL('.', import.meta.url) })
      .filter((path) => !path.endsWith('.test.tsx'))
      .filter((path) => /['"]glass /.test(read(path).toString()))
    expect(using.sort()).toEqual([
      'src/components/DetailView.tsx',
      'src/components/SelectionBar.tsx',
      'src/components/detail/Trailer.tsx',
      'src/components/shell/GlassMenu.tsx',
      'src/components/shell/MobileNav.tsx',
    ])
    const filters = globSync('src/**/*.tsx', { cwd: new URL('.', import.meta.url) }).filter(
      (path) => /backdrop-(blur|filter|saturate)/.test(read(path).toString()),
    )
    expect(filters).toEqual([])
  })

  it('has the prefixed filter too, which Safari needs before 18', () => {
    const own = [...css.matchAll(/(?<!-webkit-)backdrop-filter: ([^;)]+\)?.*);/g)].map((m) => m[1])
    const prefixed = [...css.matchAll(/-webkit-backdrop-filter: (.+);/g)].map((m) => m[1])
    expect(own.length).toBeGreaterThan(1)
    expect(prefixed).toEqual(own)
  })

  it('has no list of selectors with a pseudo-element before `solid`, which would lose it', () => {
    expect(css).not.toMatch(/::(before|after),\n[^{}]*\{\s*@variant solid/)
    expect(css).not.toMatch(/,\n[^{},]*::(before|after) \{\s*@variant solid/)
  })

  it('becomes solid by choice, by the system and without the filter', () => {
    const solid = /@custom-variant solid \{([\s\S]*?)\n\}/.exec(css)?.[1] ?? ''
    expect(solid).toContain('[data-solid] &')
    expect(solid).toContain('(prefers-contrast: more), (prefers-reduced-transparency: reduce)')
    expect(solid).toContain('@supports not ((backdrop-filter: blur(1px))')
  })
})

// The address of the page on the private category is in the list for admins.
it('only admin pages load the links to the documentation for admins', () => {
  const using = globSync('src/**/*.{ts,tsx}', { cwd: new URL('.', import.meta.url) })
    .filter((path) => !/\.test\.tsx?$/.test(path))
    .filter((path) => /docs\/admin'|\/AdminDocsLink'/.test(read(path).toString()))
  expect(using).toContain('src/pages/admin/AdminDocsLink.tsx')
  expect(using.filter((path) => !path.startsWith('src/pages/admin/'))).toEqual([])
  expect(read('src/lib/docs/index.ts').toString()).not.toMatch(/private|adult|stashdb/i)
})
