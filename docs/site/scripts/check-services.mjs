#!/usr/bin/env node
// The versions in the table of the page "Services and versions" are the
// minimum versions in the code, and no service is missing or left over.
import { existsSync, readdirSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'

const root = fileURLToPath(new URL('../../..', import.meta.url))
const adapters = join(root, 'crates/adapters')
const page = 'docs/site/src/content/docs/services.md'

/** 5.0.0.0 is "5.0", 4.0.4.0 is "4.0.4". */
const short = (parts) => {
  const numbers = parts.split(',').map((part) => part.trim())
  while (numbers.length > 2 && numbers.at(-1) === '0') numbers.pop()
  return numbers.join('.')
}

const inCode = new Map()
for (const name of readdirSync(adapters)) {
  const file = join(adapters, name, 'src/lib.rs')
  if (!existsSync(file)) continue
  const code = readFileSync(file, 'utf8')
  const service = code.match(/^ {4}display_name: "([^"]+)",/m)?.[1]
  const value = code.match(/^ {4}min_version: (.+),$/m)?.[1]
  const constant = code.match(new RegExp(`const ${value?.replace(/\W/g, '.')}: Version = (.+);`))?.[1]
  const version = (constant ?? value)?.match(/^Version::new\(([\d, ]+)\)$/)?.[1]
  if (!service || !version) throw new Error(`No name or minimum version found in ${file}`)
  // A public API without releases: the number there only stands for "the current one".
  inCode.set(service, value === 'API_VERSION' ? 'any' : short(version))
}

const table = readFileSync(join(root, page), 'utf8').split('## Supported services')[1]?.split('\n## ')[0] ?? ''
const onPage = new Map()
// Without the heading of the table and the line below it.
for (const row of table.split('\n').filter((line) => line.startsWith('|')).slice(2)) {
  const cells = row.split('|').map((cell) => cell.trim())
  if (onPage.has(cells[1])) throw new Error(`${page}: ${cells[1]} is there twice`)
  onPage.set(cells[1], cells[3])
}

let wrong = 0
for (const service of new Set([...inCode.keys(), ...onPage.keys()])) {
  const [code, text] = [inCode.get(service), onPage.get(service)]
  if (code === text) continue
  wrong += 1
  console.error(`${page}: ${service} is "${text ?? 'missing'}" there and "${code ?? 'missing'}" in crates/adapters`)
}
if (wrong > 0) process.exit(1)
console.log(`Service versions: ok (${inCode.size} services)`)
