#!/usr/bin/env node
// Every page and heading the app links to exists on the built site, at the
// address the app uses. Run after the build.
import { existsSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'

import { ADMIN_DOCS } from '../../../web/src/lib/docs/admin.ts'
import { DOCS, DOCS_SITE } from '../../../web/src/lib/docs/index.ts'

const dist = fileURLToPath(new URL('../dist', import.meta.url))

function problem(target) {
  const [path, anchor] = target.split('#')
  const file = join(dist, path, 'index.html')
  if (!path.endsWith('/') || !existsSync(file)) return 'no such page'
  const html = readFileSync(file, 'utf8')
  if (!html.includes(`<link rel="canonical" href="${DOCS_SITE}${path}"`)) {
    return `the page is not published at ${DOCS_SITE}${path}`
  }
  if (anchor !== undefined && !new RegExp(`<h[1-6][^>]* id="${anchor}"`).test(html)) {
    return 'no such heading'
  }
}

const lists = [DOCS, ADMIN_DOCS].map(Object.entries)
if (lists.some((list) => list.length === 0)) {
  console.error('web/src/lib/docs: a list of targets is empty')
  process.exit(1)
}

let wrong = 0
const targets = lists.flat()
for (const [topic, target] of targets) {
  const why = problem(target)
  if (!why) continue
  wrong += 1
  console.error(`web/src/lib/docs: ${topic} leads to ${target}: ${why}`)
}
if (wrong > 0) process.exit(1)
console.log(`Links from the app: ok (${targets.length} targets)`)
