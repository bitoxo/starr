import ts from 'typescript'
import { describe, expect, it } from 'vitest'

/*
 * Every text a person reads comes from a locale key, so a new language reaches every page. This
 * fails on text with letters written straight into JSX: element text (`<p>Save</p>`, `{'Save'}`,
 * `{ok ? 'Yes' : 'No'}`), the attributes assistive technology reads or shows (`aria-label`,
 * `title`, `alt`, `placeholder`) and the text props of Starr's components (`label`, `hint`, …).
 */

const sources = import.meta.glob<string>(['/src/**/*.tsx', '!/src/**/*.test.tsx'], {
  query: '?raw',
  import: 'default',
  eager: true,
})

/** Not words to translate: names, codes and examples that read the same in every language. */
const ALLOWED = new Set([
  // Metadata sites, by their own names.
  'TMDB',
  'IMDb',
  'TVDB',
  // Licence names.
  'CC0 1.0',
  'CC BY-NC-SA 3.0',
  // A command typed on the server.
  'starr admin recover &lt;username&gt;',
  // Example values in form fields.
  'smtp.example.org',
  'starr@example.org',
  'https://watch.example.com',
])

/** Attributes people read or hear. */
const TEXT_ATTRIBUTES = new Set(['aria-label', 'aria-description', 'title', 'alt', 'placeholder'])
/** Text props of Starr's own components; their values may also be keys or ids (`inbox.plan.review`). */
const TEXT_PROPS = new Set(['label', 'hint', 'description', 'eyebrow'])
const KEY_OR_ID = /^[a-z][\w]*([.-][\w]+)+$/

const hasLetters = (text: string) => /\p{L}/u.test(text)

/** The literal text pieces an expression can evaluate to (`a ? 'Yes' : 'No'`, `` `${n} items` ``). */
function texts(node: ts.Expression): string[] {
  if (ts.isStringLiteralLike(node)) return [node.text]
  if (ts.isTemplateExpression(node)) {
    return [node.head.text, ...node.templateSpans.map((span) => span.literal.text)]
  }
  if (ts.isParenthesizedExpression(node)) return texts(node.expression)
  if (ts.isConditionalExpression(node)) return [...texts(node.whenTrue), ...texts(node.whenFalse)]
  if (ts.isBinaryExpression(node)) {
    const op = node.operatorToken.kind
    if (op === ts.SyntaxKind.AmpersandAmpersandToken) return texts(node.right)
    if (op === ts.SyntaxKind.BarBarToken || op === ts.SyntaxKind.QuestionQuestionToken) {
      return [...texts(node.left), ...texts(node.right)]
    }
  }
  return []
}

/** The hard-coded texts of one file, as `line: text`. */
function literals(path: string, source: string): string[] {
  const file = ts.createSourceFile(path, source, ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX)
  const found: string[] = []
  const report = (node: ts.Node, text: string) => {
    const trimmed = text.replace(/\s+/g, ' ').trim()
    if (!hasLetters(trimmed) || ALLOWED.has(trimmed)) return
    const { line } = file.getLineAndCharacterOfPosition(node.getStart())
    found.push(`${path}:${line + 1}: ${trimmed}`)
  }
  const visit = (node: ts.Node) => {
    if (ts.isJsxText(node)) {
      report(node, node.getText())
    } else if (ts.isJsxExpression(node) && node.expression && !ts.isJsxAttribute(node.parent)) {
      for (const text of texts(node.expression)) report(node, text)
    } else if (ts.isJsxAttribute(node) && node.initializer) {
      const name = node.name.getText()
      const value = ts.isJsxExpression(node.initializer)
        ? node.initializer.expression && texts(node.initializer.expression)
        : ts.isStringLiteral(node.initializer)
          ? [node.initializer.text]
          : []
      for (const text of value ?? []) {
        if (TEXT_ATTRIBUTES.has(name)) report(node, text)
        else if (TEXT_PROPS.has(name) && !KEY_OR_ID.test(text)) report(node, text)
      }
    }
    ts.forEachChild(node, visit)
  }
  visit(file)
  return found
}

describe('no hard-coded UI text', () => {
  it('finds the sources', () => {
    expect(Object.keys(sources).length).toBeGreaterThan(50)
  })

  it('has every text in JSX from a locale key', () => {
    const found = Object.entries(sources).flatMap(([path, source]) => literals(path, source))
    expect(found).toEqual([])
  })

  it('catches element text, string children and text attributes, but not keys or names', () => {
    const source = `
      const a = <p>Save changes</p>
      const b = <p>{'Cancel'}</p>
      const c = <button aria-label="Close" title={t('x')} />
      const d = <input placeholder="Search…" />
      const e = <p>{t('actions.save')} · 42 — TMDB</p>
      const f = <a className="text-text" href="/login">TMDB</a>
      const g = <p>{ok ? 'Yes' : t('no')}</p>
      const h = <p>{\`\${n} items\`}</p>
      const i = <button aria-label={'Back'} />
      const j = <FormField label="Name" hint={t('x')} />
      const k = <Item label="inbox.plan.review" grid="private-grid" />
    `
    expect(literals('x.tsx', source).map((l) => l.replace(/^x\.tsx:\d+: /, ''))).toEqual([
      'Save changes',
      'Cancel',
      'Close',
      'Search…',
      '· 42 — TMDB',
      'Yes',
      'items',
      'Back',
      'Name',
    ])
  })
})
