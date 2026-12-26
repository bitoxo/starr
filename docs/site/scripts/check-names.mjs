#!/usr/bin/env node
// Every STARR_ variable the pages name exists in docs/configuration.md.
import { readdirSync, readFileSync } from 'node:fs'
import { join, relative } from 'node:path'
import { fileURLToPath } from 'node:url'

const root = fileURLToPath(new URL('../../..', import.meta.url))
const known = new Set(
  Array.from(
    readFileSync(join(root, 'docs/configuration.md'), 'utf8').matchAll(/^\| `(STARR_\w+)` \|/gm),
    ([, name]) => name,
  ),
)
if (known.size === 0) throw new Error('No variables found in docs/configuration.md')

let unknown = 0
const pages = join(root, 'docs/site/src')
// Written from the list itself, and possibly by an earlier run.
const generated = join(pages, 'content/docs/configuration.md')
for (const entry of readdirSync(pages, { recursive: true, withFileTypes: true })) {
  if (!entry.isFile() || !/\.(md|mdx|astro)$/.test(entry.name)) continue
  const file = join(entry.parentPath, entry.name)
  if (file === generated) continue
  readFileSync(file, 'utf8')
    .split('\n')
    .forEach((line, index) => {
      // `STARR_*` and `STARR_IMAGE_*` as a way to speak of several are fine.
      // The underscores keep out names like `__STARR_RELEASE__`.
      for (const [name] of line.matchAll(/(?<![A-Z0-9_])STARR_[A-Z0-9_]*[A-Z0-9](?![A-Z0-9_])/g)) {
        if (known.has(name)) continue
        unknown += 1
        console.error(`${relative(root, file)}:${index + 1}: ${name} is not in docs/configuration.md`)
      }
    })
}
if (unknown > 0) process.exit(1)
console.log(`Variable names: ok (${known.size} known)`)
