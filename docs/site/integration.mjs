// What the site takes from outside docs/site: the configuration reference and
// the numbers of the releases it describes.
import { readFileSync, writeFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'

const source = new URL('../configuration.md', import.meta.url)
const page = new URL('./src/content/docs/configuration.md', import.meta.url)
const changelog = new URL('../../CHANGELOG.md', import.meta.url)
const cargo = new URL('../../Cargo.toml', import.meta.url)

// The topmost release in the changelog. Only final releases have an entry
// there, while the version in Cargo.toml can also be that of a beta.
export const release = readFileSync(changelog, 'utf8').match(/^## (\d+\.\d+\.\d+) /m)?.[1]
if (!release) throw new Error('No release in CHANGELOG.md')

// While the version in Cargo.toml is a beta, main (and so this site) also
// describes the release it leads to: `0.17.0` for `0.17.0-beta.1`.
const version = readFileSync(cargo, 'utf8').match(/^\[workspace\.package\]\nversion = "(.+)"$/m)?.[1]
if (!version) throw new Error('No version in Cargo.toml')
export const beta = version.includes('-') ? version.split('-')[0] : null

/** docs/configuration.md as a page: its title and note move to the front matter. */
function writeConfigurationPage() {
  const [, title, body] =
    readFileSync(source, 'utf8').match(/^# (.+)\n+<!-- Generated .*? -->\n+([^]*)$/) ?? []
  if (!title) throw new Error('docs/configuration.md no longer starts with a title and its note')
  // A hook for the styles: tables this wide need another layout on a phone.
  const tables = body.replace(/^\|.*\n(?:\|.*\n)+/gm, '<div class="variables">\n\n$&\n</div>\n')
  const content = `:::note
This page is written from Starr's \`main\` branch. If your release does not know a variable, it came later: \`starr --help\` lists the ones yours has.
:::

${tables}`
  const frontmatter = {
    title,
    description: 'Every environment variable Starr reads, with its default.',
    editUrl: 'https://github.com/bitoxo/starr/edit/main/crates/starr-server/src/config.rs',
  }
  const lines = Object.entries(frontmatter).map(([key, value]) => `${key}: ${JSON.stringify(value)}`)
  writeFileSync(page, `---\n${lines.join('\n')}\n---\n\n${content}`)
}

/**
 * Markdown links are written from the root of the site (`/configuration/`) and
 * get the base path here, so no page knows where the site is published.
 */
function basePath(base) {
  const prefix = base.replace(/\/$/, '')
  return {
    name: 'starr-base-path',
    element: {
      filter: ['a', 'img'],
      visit(node, ctx) {
        const key = node.tagName === 'a' ? 'href' : 'src'
        const target = node.properties?.[key]
        if (typeof target === 'string' && /^\/(?!\/)/.test(target)) {
          ctx.setProperty(node, key, prefix + target)
        }
      },
    },
  }
}

export function starrDocs() {
  return {
    name: 'starr-docs',
    hooks: {
      'astro:config:setup'({ config }) {
        writeConfigurationPage()
        config.markdown.processor.options.hastPlugins.push(basePath(config.base))
      },
      'astro:server:setup'({ server, logger }) {
        const file = fileURLToPath(source)
        server.watcher.add(file)
        server.watcher.on('all', (event, path) => {
          if (path !== file || event === 'unlink') return
          try {
            writeConfigurationPage()
          } catch (error) {
            // `just gen-config-docs` empties the file before it writes it.
            logger.warn(`${error.message}; keeping the page as it was`)
          }
        })
      },
    },
  }
}
