/** Where the documentation links in `within` lead, as paths of the site; opened in a new tab. */
export function docsLinks(within: ParentNode = document.body): string[] {
  const site = 'https://bitoxo.github.io/starr'
  return Array.from(within.querySelectorAll<HTMLAnchorElement>(`a[href^="${site}"]`)).map(
    (link) => {
      if (link.target !== '_blank' || link.rel !== 'noreferrer') throw new Error(link.outerHTML)
      return (link.getAttribute('href') ?? '').slice(site.length)
    },
  )
}
