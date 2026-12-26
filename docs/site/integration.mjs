// What the site takes from outside docs/site: the configuration reference and
// the number of the release it describes.
import { readFileSync, writeFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'

const source = new URL('../configuration.md', import.meta.url)
const page = new URL('./src/content/docs/configuration.md', import.meta.url)
const manifest = new URL('../../Cargo.toml', import.meta.url)

// The workspace version is raised by the release pull request, so it names the
// latest release at any time.
export const release = readFileSync(manifest, 'utf8').match(
  /^\[workspace\.package\][^[]*?^version = "([^"]+)"/m,
)?.[1]
if (!release) throw new Error('No workspace version in Cargo.toml')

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
