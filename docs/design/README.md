# Design system: "Nachtaufnahme" (night exposure)

Starr's visual design system; the web UI follows it. This file is the source of truth for tokens, typography, shapes, motion and patterns, and it applies to everything in `web/`. UI contributions should follow it: use the tokens and components described here instead of new colors, fonts or one-off styles, and propose a change to this file first when a pattern is missing. The labels A1–A7 on some sections are stable names that code comments may cite.

## Direction

The poster love and warmth of Letterboxd, the calm and generosity of Apple TV. A dark, slightly blue night sky on which the covers glow. Exactly one accent, Polaris gold, which always means "something happens here": request, focus, attention.

1. **Covers are the stage.** The chrome steps back; color comes from posters, albums and scenes, and only from the title being shown, behind it (see "Color from the cover").
2. **One accent, one meaning.** Polaris gold only for the primary action of a view **or of a focused context** (hero, preview card, info strip, detail request card, the Inbox's suggestions) and for focus; rows of equal rank never get gold. Categories and states have their own quiet colors, used as dots and chips only.
3. **Two audiences, one system.** Members get a streaming-like stage with generous whitespace; admins get the same tokens in a dense, calm working view.

Starr ships **dark only** in v1. All colors are tokens so a light theme can be added later.

## Logo

Star trails around Polaris: a long exposure where all stars circle the one fixed star, much like Starr is the fixed point the services revolve around. It is deliberately not a four-pointed sparkle, which today reads as "AI".

- Files: `logo/starr-mark.svg` (on dark), `logo/starr-mark-on-light.svg`, `logo/starr-app-icon.svg` (with background), `logo/starr-home-icon.svg` (home screen), `web/public/favicon.svg`.
- Home screen icon: the mark at 86 % on a square, opaque ground, because phones cut the corners themselves; it stays inside the circle Android may cut (80 % of the width). After a change to `starr-home-icon.svg` or `favicon.svg`, render the files in `web/public/` again from the repo root with ImageMagick 7:

  ```sh
  for icon in apple-touch-icon:180 icon-192:192 icon-512:512 icon-maskable-1024:1024; do
    magick -density 192 docs/design/logo/starr-home-icon.svg -resize "${icon#*:}" \
      -alpha off -depth 8 -strip -colors 32 "PNG8:web/public/${icon%:*}.png"
  done
  magick -background none -density 1536 web/public/favicon.svg -resize 32 web/public/favicon.ico
  ```

- Wordmark: "starr" in lowercase, Bricolage Grotesque 800, `wdth` 78, letter-spacing −0.035em. Set as text, not an image.
- Minimum size 16 px. Never recolor the trails in a category color; Polaris stays gold.

## Color tokens

| Token | Value | Use |
|---|---|---|
| `night-0` | `#0B0F15` | page ground |
| `night-1` | `#121821` | surfaces, sidebar, tables |
| `night-2` | `#1A2230` | raised: dialogs, popovers, active nav |
| `line` | `#263042` | hairlines, borders |
| `text` | `#E9EDF2` | primary text ("starlight") |
| `text-2` | `#9AA6B8` | secondary text |
| `text-3` | `#7E8BA1` | captions, table headers (≥ 4.5:1 on all night surfaces) |
| `polaris` | `#F3C46B` | the accent: primary action, focus ring, logo star |
| `polaris-ink` | `#1D1505` | text on polaris |
| `cat-movies` / `cat-series` / `cat-music` / `cat-adult` / `cat-podcasts` / `cat-audiobooks` | `#E8935A` / `#5FB8C9` / `#E07AA6` / `#D95B55` / `#A99CF2` / `#B5C46B` | category dots and chips only |
| `ok` / `info` / `warn` / `bad` | `#5CC08A` / `#6AA8EA` / `#E3A54A` / `#E5645B` | states: available, in progress, needs attention, failed |
| `data-1` / `data-2` / `data-3` / `data-4` | `#3F5878` / `#5F80A8` / `#8DB0D8` / `#C9DEF5` | amounts in charts, little to much (see "Charts") |

Chips: tinted background (`color-mix` 16 %), text 82 % toward white, leading dot in full color.

### Color from the cover (A1)

More color comes into the member area only from the title being shown, and only behind it. Polaris stays the only accent.

- **Ambient layer** (Discover hero, movie/series detail overlay, scene page): the current title's backdrop, scaled to cover the page, blurred (≈ 70 px), slightly saturated and dimmed, behind the content as a non-interactive `aria-hidden` layer; it cross-fades with `--dur-ambient` when the title changes (the blur is static, only opacity changes). Its opacity has a **hard cap in CSS** (not per image) so that `text`, `text-2` and `text-3` keep ≥ 4.5:1 against the darkest to lightest pixels it can produce over `night-0`, measured on sample images.
- **Flat tint** (album detail overlay, genre tiles): one color sampled from the cover in the browser (8×8 canvas from the proxied cover, averaged in OKLCH, kept in memory) fills the surface as `color-mix(in oklch, var(--tint) 22%, var(--night-1))`, the tint clamped to OKLCH lightness ≤ 0.30 and chroma ≤ 0.08. No gradient. A unit test covers the clamp and the contrast of all text tokens against the clamped extremes.
- **Image blend:** a backdrop may fade into the ground with one mask at its edge, and text on an image sits on an image-level scrim. These belong to the image, not to chrome. Beside them there are only the two edge fades and the light on the glass of the phone's navigation (see "Glass").
- **Never** on sidebar, header, menu, buttons, chips, dialog chrome or admin screens; the primary button never takes the cover color; category colors stay dots and chips. What shines through the phone's glass is the page behind it, never a colour taken for the navigation.
- **Private:** only inside the unlocked private area; nothing sampled from an adult image is stored (no `localStorage`, no server field).
- **Fallback:** without an image the surface stays `night-0` / `night-1`, never a category color.

## Typography

| Role | Face | Settings |
|---|---|---|
| Display (titles, cover titles, wordmark) | Bricolage Grotesque (variable: wght, wdth, opsz) | 650–800, `wdth` 78–90, tight tracking |
| UI and body | Instrument Sans (variable: wght, wdth) | 400 / 500 / 600 / 700, 15 px base, line-height 1.55 |
| Meta and data (years, runtimes, sizes, counters, dates in lists) | Instrument Sans | inherits the surrounding weight; tabular figures (`type-data`) |
| Uppercase labels (table headers, `dt`, small section headings, sidebar groups) | Instrument Sans | 500, uppercase, tracking 0.06em (`type-label`) |
| Codes read or typed character by character (setup token, TOTP key, recovery codes) | Instrument Sans | tabular figures, tracking 0.08em (`type-code`); TOTP inputs `tracking-widest` |

Scale (px): 12 · 13 · 15 · 18 · 21 · 28 · 40 · 52. The tokens are rem on the browser's default root (16 px, left untouched); body text is 15 px through the base token. Arbitrary rem widths (page, dialogs, grid columns) follow the text. There is no monospace face: names, usernames, URLs and IDs are plain text, and `pre` logs use Instrument Sans too (alignment there is approximate). All fonts are OFL and bundled via `@fontsource-variable/*` (no font host at runtime).

## Shape, space, motion

- Radius: 6 (controls), 10 (covers, cards), 16 (panels); pills for buttons, chips, search.
- Spacing on a 4 px grid; layout with flex or grid `gap`. Tailwind's spacing unit is set to 4 CSS px (not 0.25 rem), so `*-1` is 4 px and `*-11` is 44 px whatever root font size the browser sets; spacing and touch targets do not scale with text.
- Touch targets: every control reaches 44 × 44 px below 1024 px (`max-lg:h-11`/`max-lg:size-11`, built into `Button`, `Input` and the shared filters); small visuals (checkbox, switch, inline title links) keep their size and get a 44 px hit area through an `after:` pseudo-element.
- Text fields: 16 px on touch devices (`pointer: coarse`, set in `index.css`), else iOS zooms into them on focus. Zooming is never disabled.
- Rows: in list and table rows, thumbs, checkboxes, meta columns, chips and action groups are vertically centred against the row (`items-center` / `align-middle`); only multi-line text blocks stay top-aligned inside. Dialogs are bounded by the viewport (24 px margin): header and actions stay, `DialogBody` scrolls.
- Cover formats per category: movies and series 2:3, music and podcasts 1:1, adult 16:9.
- Covers lift 3 px and scale 1.03 on hover and keyboard focus, `--dur-2`; the 2 px Polaris ring marks **keyboard focus only**. Under reduced motion: ring only, no lift or scale.
- Icons: Lucide, one stroke width. No emoji.

### Motion (A2)

Motion explains where something came from and where it goes. Text, form and colour carry the information; motion never carries it alone and never delays a task.

1. **The more frequent an action, the shorter and smaller its motion.**
2. **A loop means "work is under way right now"**: a spinner, a loading skeleton, the string of beads. It ends with the state and pauses off screen and in a hidden tab; at most one string of beads moves per view. The hero's auto-advance is the one other thing that goes on by itself (A5).
3. **Nothing shifts unprompted.** Space is reserved, or it opens because the user asked.
4. **Exits take 0.7× the entrance.** At most one playful element per view.
5. **Never moves:** tables on sort and filter, charts, counting numbers, anything on scroll, warnings and errors (their colour may change once), anything that merely waits for a person. Private content behaves like everything else.

| Token | Value | Use |
|---|---|---|
| `--dur-1` | 120 ms | press, hover tint, icon swap |
| `--dur-2` | 200 ms | toggle, tick, image fade, menus, popovers, cover lift, focus ring |
| `--dur-3` | 320 ms | preview card, sidebar, moving marker (tabs, segments), rows that arrive or leave, disclosure, selection bar, dialog, a state's colour |
| `--dur-4` | 480 ms | the lens of the phone's menu, progress and line fill, the tick at "ready", detail overlay and scene page entrance, page transition |
| `--dur-flow` | 2 400 ms | one round of the flow and pulse in the string of beads |
| `--dur-ambient` | 1 200 ms | ambient layer cross-fade |
| `--dur-hero` | 7 s dwell, 600 ms cross-fade | hero auto-advance |
| `--ease-out` | `cubic-bezier(0.2, 0.8, 0.2, 1)` | entrances, reveals; the default |
| `--ease-in-out` | `cubic-bezier(0.65, 0, 0.35, 1)` | moves, sidebar, cross-fades, progress |
| `--ease-playful` | `cubic-bezier(0.34, 1.4, 0.64, 1)` | at most one element per view: the detail cover or scene image "settling", a success tick; the lens swelling as it is lifted |
| `--ease-lens` | `cubic-bezier(0.3, 1.25, 0.5, 1)` | the lens's way to another item |

- **Only tokens.** The defaults of Tailwind (`transition-*`) and tw-animate-css (`animate-in`, `animate-out`) are bound to them, so a class without a duration is on a token too. No literal durations or curves in components.
- **`transform` and `opacity` only** (with `translate` and `scale`). Exceptions: colours; a progress ring's stroke; the corners of a moving marker, which make up for its scaling so that round ends stay round; the preview card's area, which grows out of the cover through `clip-path` (A3); and the height of a place the user opens or closes (a disclosure, a selection bar), never of anything that changes by itself. Text blocks of an entrance stagger 40 ms per block, at most 8.
- **Progress glides forwards only** (`ProgressFill`, `useFell`): to a higher value with `--dur-4`. On first paint, at a lower value (the next season, a second try) and with reduced motion it is there at once. Never an invented percentage; the text beside the bar carries the figure.
- **Moving marker** (`Marker`): the surface or line of the chosen tab, segment, pill or navigation entry glides there from the one before (`--dur-3`), also into another line of a wrapped row, and only when the choice changes: never on first paint, on resizing or with another language. Content switches at once. Filters with several choices keep plain toggles.
- **Press feedback:** a pressed button gives way at once (scale 0.97, `--dur-1`), and a control changes its own state in place: the switch's thumb slides, the checkbox's tick appears with `--dur-2`.
- **From press to result:** a button whose action takes a while is an `ActionButton`. It takes no second press but keeps its focus, its name and its width; after 150 ms a spinner stands in for its icon, after 1.5 s two words say what is happening ("Requesting…"), which screen readers hear once. The result takes its place and the neighbours glide; after an error it is the button again, with the message. Only the pressed button shows it, never its whole row or table; others like it are `blocked` meanwhile, with nothing to see. A switch does the same with `busy`. The second press of a double click never acts on what follows: the next row under the pointer or with the focus, the page below a closing dialog (`pressGuard`, for the whole app). Nothing is claimed before the server has answered; the follow button alone changes at once and shows the wait beside its new word.
- **Waiting for something in the background** (a match, a scan, a check): one calm line, `UnderWay`. Members are not told which service it waits for.
- **Overlays open and close with motion.** Menus and popovers grow from their trigger, not from their own centre; dialogs fade and scale slightly; all of them leave the same way in 0.7× the time. The bell swings once when something new arrives.
- Page and overlay transitions use the View Transitions API through React Router's `viewTransition` where supported, else a plain fade. No animation library: CSS and small hooks.
- **Reduced motion** (`prefers-reduced-motion: reduce`): everything stays usable without moves, scaling, parallax, auto-advance or loops; cross-fades ≤ 120 ms opacity or none; the preview card appears without growing, progress and lines jump to their value, a wait is told by its icon and text. CSS through Tailwind `motion-safe:`/`motion-reduce:`, script-driven motion through one `useReducedMotion()` hook.

## Patterns

### Swimlane cards: preview card plus info strip (A3)

- **No caption in lanes:** a lane shows covers only, no title or year below. The cover's link carries the accessible name "Title (Year), state"; the state stays visible without hover as a `StateChip` on the cover's lower corner (form + color): Requested, Coming, There, or There, in part, with labels from the state table.
- **Preview card "Morph"** (pointer hover and keyboard focus): the cover itself turns into a landscape card. The card's area grows out of the cover's rectangle (`clip-path`, the one exception to "transform and opacity only"), the poster flies (FLIP) to land as a small poster over the backdrop's lower edge, the backdrop fades into the card's flat cover tint (A1; no edge, no divider, no text on the image), and the cover's colour glows softly behind the card (blurred, opacity hard-capped at 0.5, nothing on it). Width 380 px for movies and series: title, rating · year · runtime or seasons · certification, up to three genres. Albums, artists, labels and podcasts have no backdrop and open **"Info-first"** (392 px, amended 2026-12-12): no header image; the cover lands at 96 px in the top left (round for artists, square otherwise) beside a kicker in small uppercase (kind or release type · secondary types, "Explicit"), the title and a subtitle (artist or author, MusicBrainz's disambiguation); below, a podcast's description (at most three lines) or the first three tracks of an album or the newest three albums of an artist or label, only when those details were already loaded before the card opened (read once, so the card never grows while open); then the facts: from three facts on a ruled sheet (uppercase `type-label` names left, values right, numbers and dates in `type-data`), fewer as quiet chips that read on their own ("240 episodes"). Then "Open in \<server\>" (Polaris) under a state line ("There · Jellyfin") for a title that is there, Request (Polaris) for a requestable one, else the state chip; plus a round "Details" button. A click on the poster, the backdrop or the title block opens the detail overlay (one target: interest in the image means "show me more"; pointer cursor, the title underlines while the pointer is on the image or the title block; Request, "Open in" and Details stay separate controls). Intent timing: 320 ms dwell; within 400 ms of a card closing (or while one is open) the next cover's card comes after 90 ms; keyboard focus opens it too and a keyboard move replaces it at once, its poster then carrying the focus ring. Opening `--dur-3` `--ease-out`, text blocks staggered 40 ms; closing runs back 0.7× as long (after an 80 ms grace on pointer leave); a scroll closes it at once, Esc animated. Kept 8 px inside the content area (first and last covers included), overlaps neighbours. `aria-hidden`, buttons out of the tab order, the actions stay in the info strip; not shown when `(hover: none)`. Reduced motion: a 120 ms cross-fade in place, nothing flies or grows.
- **Info strip** (keyboard and touch): a fixed strip under the lane shows the lane's current cover: 16:9 image, title (artist for albums), rating · year · runtime/seasons/track count · certification · genres, a two-line synopsis, Request (or the state chip, plus "Open in \<server\>" for an available title) and Details. It follows the roving focus while focus is in the lane, and the selected cover on touch layouts (first tap selects, a tap on the selected cover opens the overlay); its two actions are the next tab stops after the lane. Collapsed for pointer users without keyboard focus.
- **Gold:** the hero's Request is the view's primary action; Request (or "Open in \<server\>" for an available title) in the preview card or info strip is gold too, because only one of them exists at a time and it belongs to the focused context (principle 2).
- **Grids** ("See all", search, private scene grid) keep a caption under the cover: they are for scanning.
- **Songs** in search are rows, not covers: a 56 px album cover, title, artist and "On “album”", the album's `StateChip` at the end; the whole row opens the album. Two rows at first (two columns from 1024 px), the rest on demand; the section keeps that height while it loads, fails or finds nothing, so the covers below never jump.
- **Missing image:** one fallback for every shape: `night-2` tile, category dot, title in the display face, line-clamped, full title in a tooltip.

### Hero "Bühne" (stage, A4)

- One full-bleed backdrop at a time, cross-fading with `--dur-hero`; the ambient layer follows the slide. Lower left, on an image scrim: rank line ("#3 Trending this week"), category chip, title in the display face, facts with tabular figures (rating · year · runtime or seasons · certification · genres), a two-line synopsis, and the actions: Request (Polaris) when not requested; otherwise the **status plaque**: borderless, 44 px high like the buttons, a 36 px icon circle in the state's tone and two lines, the state from the state table and a detail the API provides ("in Jellyfin since Nov 3", "Waiting for approval", "requested Nov 2"; one line when there is none), then a hairline before the buttons; when all of it or a part is there (the hero then offers no request), **"Open in \<server\>" is the slide's one Polaris action**; plus a ghost "Details" that opens the detail overlay. All hero buttons are 44 px. At 390 px the action row wraps under the plaque.
- **Top-10 strip** below the copy: ten poster thumbnails as a tab list ("Choose title"), the current one `aria-current` with the dwell progress as a 3 px bar along its bottom edge; previous/next and pause/play beside it. At 390 px the strip scrolls horizontally and the copy sits below the image.
- Discover shows the mixed top 10 of movies and series the member may see (never music, it has no backdrops); category pages show the category's own top 10.
- Size 62 vh at ≥ 1024 px (max 620 px); below 16:9, on phones 4:3, because the header floats on the image, and at most 70 % of the screen's height. Backdrops `w1280` (≥ 1024 px) or `w780`, thumbnails `w154`, through the image proxy; the first slide eager, the rest after idle. Text contrast measured for 4.5:1 on the actual pixels of sample slides.

### Carousels (A5: the hero and any later carousel)

- Auto-advance every 7 s; pauses while hovered, while focus is inside, while the tab is hidden and after the user pressed pause; any manual navigation (thumbnail, previous/next, arrow keys) resets the dwell.
- Visible pause/play button with a changing label ("Pause carousel" / "Play carousel"), previous/next buttons, the thumbnail tab list.
- `aria-roledescription="carousel"` on a labelled region ("Top 10 this week"); each slide a `group` with `aria-roledescription="slide"` and the label "3 of 10: Title"; inactive slides `inert`; live region `off` while auto-advancing, `polite` after user navigation.
- Keyboard: Tab reaches the slide's actions and the controls; Left/Right move slides while focus is in the carousel. Touch: native scroll snap, no scroll hijacking.
- Reduced motion: no auto-advance (a quiet "Autoplay off" next to the controls), instant switch instead of the cross-fade.

### Glass: the phone's header and menu

Below 1024 px the content is the whole screen and the navigation floats on it. Glass (`.glass` in `index.css`) is the material of that one layer: the header, the menu, the selection bar that takes the menu's place, and the buttons over the image of the detail view. **Never in the content, never on dialogs, sheets, toasts or menus that open, never glass on glass, never from 1024 px.** At most three places on a screen: wordmark, bell with account, menu or selection bar (each with its round button); or, in the detail view, which covers all of these, close, trailer and the link to YouTube while it plays.

- **Material:** what is behind, blurred by 9 px, saturation 1.9, brightness 0.52, over a darker middle (`night-0`, 26 %; 38 % over an image, `.over-image`), a light rim and a soft sheen at the top. What has a surface of its own on the glass (a badge, the avatar) is opaque.
- **Contrast is a hard rule:** at least 4.5:1 for every label and icon, the chosen one, the lens and the badge included, over any page: white, black and strong colours. It is measured on the pixels behind the glyphs, not worked out from tokens; measure again after any change to the material. The chosen item gets greyer, not just lighter, because a white veil over a white page breaks the rule.
- **Menu** (`GlassMenu`): a capsule 60 px high, 16 px from the sides and at most 460 px wide with the search, 12 px above the edge or up to 12 px into the home line's zone. Discover, For you, Requests, Profile, and Private while it is open; the search is a round button beside them. Admins: Inbox, Requests, People, Services, Settings, as in the sidebar. A phone on its side: 48 px, icon beside label.
- **It stays put** while the page scrolls. It leaves only while a text field has the focus (`useTyping`) or something is selected, and by moving: under an opacity glass loses what is behind it.
- **The lens** (`shell/lens.ts`) marks the chosen item. It glides to a tapped one at once, before the page is there, and back if the page does not come. A finger can drag it: it follows, enlarges what is below it with a fine colour fringe, gives a little at the ends, and opens the nearest item when let go; a cancelled gesture goes back. What it enlarges are copies, hidden from assistive technology and without text of their own. Dragging is an extra: tap, keyboard and screen reader do everything.
- **Pages of an admin place** (`PlaceNav`): above the title, on every screen. A row of pills for Requests and People, which wraps on a phone; a way back to the list for a page of Settings. Links, not tabs: each page has its own address.
- **Selection bar** (`SelectionBar`): while rows or tiles are selected it has the menu's place, with its shape, height and distances: count and actions in the capsule, and the round button ends the selection. More actions than fit scroll sideways. The menu below is `inert`. A remark or an error stands above it on a solid card. From 1024 px it is a solid bar that sticks above the list. The bar in the detail view (seasons, albums) covers no menu and stays as it is, and so does a bar that belongs to its page for good.
- **Mode pills** (`ModePill`): "Member view" and the open private area, each with its way out. Solid, 36 px high with 44 px targets, below the header, or in its line from 768 px and on a phone on its side. They stay while the page scrolls. From 1024 px a strip and the pill beside the search say the same.
- **Header:** no bar and no line. The hero and the ambient layer reach up under it, to below the clock. An announcement is a card above it that scrolls away with the page; the bell keeps it.
- **Edge fades:** content fades into `night-0` under the header and the menu, without blur or line. They never lie on a selection bar.
- **Solid instead** (`solid:` variant): with the member's switch "Less transparency" (Preferences; for admins in the account menu; per device), with `prefers-contrast: more` or `prefers-reduced-transparency`, and where the browser cannot blur what is behind. Same shapes, `night-2`.
- **Reduced motion:** the lens is in its new place at once, and nothing is enlarged or stretched.

### Scrolling and the menu

- **Every page has its place** (`lib/scrollPlaces.ts`). Opened anew it starts at its top. A navigation entry and a link back (`OWN_PLACE`) return to where that page was, Back and Forward to where that history entry was, also when the content comes later. A filtered list has a place of its own.
- **Within a page nothing scrolls by itself:** opening and closing a title, filters, typing a search, tabs (`KEEP_PLACE` where they are routes). A layer that closes gives the focus back without moving the page.
- **A tap on the active entry** of the navigation goes to the top, smoothly, at once with reduced motion. Once there, the next tap takes the filters off. From a page below it leads to the entry's start page.
- **Room of the bars:** `--header-room` (header) and `--bar-room` (menu), each with what the screen keeps for itself there; from 1024 px, without them, only that. Pills below the header add `--pill-room`, which `--header-room` contains. Everything that sticks to the upper or lower edge is placed with them. Toasts stand 12 px above the menu, above a selection bar while one shows (`toastsAbove`), and above the button just pressed where they would cover it (`toastsClear`), at every width.
- **Long press:** navigation (`nav-hold`) neither selects its text nor opens a link preview. Content does both as usual.

### The screen's edges

The page fills the whole screen (`viewport-fit=cover`), also below the clock, the home line and the rounded corners. Grounds and images reach the edge; text and controls never do. That holds at every width, upright and on its side, and on a screen that keeps nothing for itself nothing changes.

- **Tokens** (`index.css`, the only place that reads `env()`): `--safe-top`, `--safe-right`, `--safe-bottom`, `--safe-left`; between them `--safe-width` and `--safe-height`, with the middle at `--safe-middle-x` and `--safe-middle-y`.
- **Touching an edge:** `top-safe-3`, `pl-safe-4` and so on are that much on top of what the screen keeps. At the lower edge the larger of the two is enough: `pb-[max(--spacing(6),var(--safe-bottom))]`.
- **Page margins:** `gutter-4 sm:gutter-10` on the page, then `px-gutter`. `bleed-gutter` goes back out to the edge, `lane-gutter` is a row that scrolls out to the edge and starts in line with the page.
- **Who takes an edge frees what is inside:** a box that touches no edge (a dialog, the detail view from 1024 px) sets `safe-none` for its content.
- **Scrolling away:** pages go below the ground at the clock (`body::before`), full-screen layers end there with a border as high as `--safe-top`. Nothing is ever readable behind the clock.
- **Layers placed by script** (menus, popovers, tooltips, the preview card) take the insets from `lib/safeArea.ts`.
- `dvh` or `inset: 0` for the height of the screen, never `100vh` or `lvh`. Zooming stays allowed.

### People and organizations (A6)

| Entity | Shape | Content |
|---|---|---|
| Performer (private), cast member (detail), artist (music) | round, 1:1 | portrait or monogram on `night-2`; name below (people are recognised by name); "Following" chip when followed |
| Studio (private) | 16:9 logo tile on `night-1`, logo contained (not cropped), radius 10 | name below; "Following" chip |
| Watch provider | 1:1 rounded square, radius 10, provider logo | provider switcher, detail facts; JustWatch credit where shown (TMDB terms) |
| Genre tile (category pages) | 16:9 tile, radius 10, flat tint from a representative cover with the cover art cropped at one edge | genre name in the display face |

Covers keep their category formats. These shapes never take a category color.

### Detail overlay (A7)

- One `DetailView` for movie, series, album and artist, opened by `?title=<kind>-<id>` as a large modal dialog (max 1120 px wide, near full height, radius 16) over the current page; full-screen below 1024 px, where it opens at its top and the close button stays. Back or Esc closes it (top layer only) and returns focus to the opening poster (the page's first heading for a deep link). The page below keeps its scroll and lane positions. An unknown `?title=` shows "not found" inside the overlay at once, no retries on 404.
- Header: backdrop with image scrim and the ambient layer behind the dialog; the cover overlapping the header edge and settling with `--ease-playful`; title, tagline, facts row with tabular figures (certification badge, runtime or seasons, release date, rating with vote count, genres); beside it the request card with one Polaris action (Request / Request n seasons / Open in …), the journey inline (no popover), "Withdraw request" while allowed; one "Notify me about new seasons" switch (hidden for ended series).
- Trailer (movies, series): a pill in one bar with the close button, at the header's top right (44 px, like the close button: glass below 1024 px, `night-0` at 85 % from there). A link to YouTube, or, where an admin lets trailers play here, a button that starts and ends the player below the bar, with the link beside it while it plays. Bar, player and request card share one right edge. Wide layouts keep the player's place free from the start, so nothing moves; on narrow ones it takes the full width and what is below glides (`--dur-4`), at once with reduced motion. Nothing covers the player: the close button, sticky otherwise, scrolls along while it plays.
- Tabs (`role="tablist"`, arrow keys, first tab focused on open): **Overview** (synopsis; where to watch: stream/rent/buy provider tiles for the region with JustWatch credit), **Seasons** (series: state per season, an "Episodes" disclosure per season; gold only after a season is selected, "All of it is there" otherwise; the list stays mounted after requesting; the bar with the action keeps its place free from the start (only a longer note about the quota opens it further, smoothly), rises over the list's lower edge and goes the same way back), **Tracks** (album), **Cast** (top 12, round, not clickable; directors/creators above), **Details** (original title and language, release and digital release dates, writers, studio, networks, external IDs).
- **Album:** the whole dialog surface takes the flat cover tint instead of a backdrop; the tracklist is the first visible content under the header, also on Overview (disc headings, position, title, track artist when it differs, length in tabular figures, total running time; "Tracklist of the 1999 release" when the group has several releases). Facts: artist (link to the artist view), release date, label, release type, length. **Artist:** round picture (the monogram without one), the disambiguation small and muted beside the name, genres, discography grid with state, follow switch. Wherever MusicBrainz genres are listed, the line "Genres from MusicBrainz (CC BY-NC-SA)" links to the licence.
- Entrance: shared-element cover transition from the clicked poster where view transitions are supported, else a `--dur-4` fade-and-rise; text blocks stagger. A cover that flew in does not settle or fade again: the poster's picture stays below it until its own image is there. Reduced motion: none.
- The private scene page (its own route) shares the request card, journey and entrance motion.

### Member requests

- **Three words** for members, in every category and wherever a title stands: Requested, Coming, There. Only how a request ended has words of its own (Declined, Failed, Withdrawn, Revoked, No longer in the library). A second line stands under the word only if it says more: waiting for approval, not found yet, takes a little longer, when it comes out, what is still missing (`web/src/lib/memberLine.ts`, for list, detail view and hero alike). It never gives a technical reason, and nothing that is stuck is called close. Where that line has no room (covers), a title of which only a part is there reads "There, in part". Admin screens keep the detailed steps.
- Each state is told once per view: the detail view's request card shows the journey and no chip that repeats it.
- `/requests` is grouped by phase (On its way · There · Closed, the last collapsed) with jump links and counts on top. Filters: type and "Show hidden" only.
- Uniform rows: one 48 × 72 px thumb slot in every row and section (music 48 × 48 centred in it), the state as chip, under it the line above if there is one, and one fixed action column: "Open" is the one visible button (neutral: rows are of equal rank, so no gold), everything else (withdraw, cancel, hide, in the browser) is in the row's menu (`RowMenu`), whose slot is reserved in every row. "Following" uses the same grid.

### String of beads (a request's journey)

`StatusJourney` shows the way of a request as one unbroken 2 px line through all its dots: top to bottom in the detail view's request card, left to right in the popover of a status chip and in admin panels. The line runs from the centre of each dot to the centre of the next, however tall a label gets.

| State | Line ahead of the live dot | Motion |
|---|---|---|
| Waiting for approval, approved, waiting for files | pale | none |
| Searching, arriving | pale | pulse on the dot |
| Coming (members) | filled to the real percentage, else pale | as searching or downloading; none when a line says why it waits |
| Downloading | filled to the real percentage, which the text says too; without one pale | pulse, a bead flowing in the filled part; without a percentage the pulse alone |
| Importing | full, `info` | pulse, bead |
| Ready | `ok` throughout | the tick settles once |
| Warning, failed | `warn` or `bad` dot, pale ahead | the colour changes once |

- Behind the live dot the line is `ok`; ahead it is a paler solid line (about 3:1 on every night surface, never dashed) and its dots are hollow.
- **Never an invented percentage.** The figures arrive every 15 s or so; the fill glides to them (`--dur-4`).
- Flow and pulse (`--dur-flow`) run as long as the work does, and stop when nobody is looking for the title any more.
- **One string moves per view:** the open popover, else the detail card, and in it the first unit that downloads or imports, else the first that is searched for or arriving.
- A change of state is shown only while it happens on screen, never replayed on opening.
- Reduced motion: the same line and fill, no transition, no loop.

### Wizard

`Wizard` (`web/src/components/Wizard.tsx`) guides through a task with an order, where a step needs explaining or happens somewhere else: an import, or adding a service (`AddServiceWizard`; editing one stays a form). A form with a few independent fields stays an ordinary dialog or page.

- **Two to five steps**, each with a one-word label that is always visible, also at 320 px. Bars and labels on top; finished steps have a tick (skipped ones don't), the current one is bold and `aria-current="step"`. The list only shows where one is, it is not a tab list.
- **One thing per step:** a heading that says what to do, at most a few short sentences, then the buttons. An outcome (found, refused, failed) is a step's content under its own heading, not a toast.
- **One gold button**, always first: going on; for a step done elsewhere the link there (new tab), with "Done, next" beside it; closing, where there is only waiting or the task is finished. Then Back, then at most one quiet way around ("I already have the file"). Buttons say what happens, not "Next", where that is possible.
- **Focus** goes to the heading when the step or its heading changes, and back to the opener at the end. Enter goes on.
- **Closing is always safe.** What is done lives on the server, so reopening lands on the right step on any device, and nothing is kept in the browser's storage. Where someone waits for days, the page shows a card with what is awaited, and at most one notification asks about it; the card stays. Typed input that would be lost asks first (`dirty`).
- **Layout:** 672 px wide dialog of steady height; the whole screen below 1024 px, buttons stacked at the bottom edge below 640 px. Steps cross-fade (`--dur-2`), nothing slides, and nothing moves under reduced motion.
- **The wizard holds no data and knows no domain.** The flow that uses it owns the current step, the server state and what next, back and close do.

### Charts

For a member's own figures ("Your listening"), in plain HTML, without a chart library.

- **One scale for amounts**, `data-1` to `data-4`, on `night-0` and `night-1`. Plain bars are `data-2`, and the one value the sentence talks about is `data-4`. In a heat map the four steps are quarters of the largest value; next to nothing (under 4 %) is `night-2`. No colour per artist, year or category, and no gold: that stays with actions. Numbers and labels wear the text colours.
- **A sentence first.** The heading says what the chart shows ("2021 was your loudest year"), the line below it has the member's own numbers. No comparison with other people.
- **A picked year** narrows only the sections right below the years (most played, when). What compares years or looks back over them always covers all.
- **Too little data, no chart.** One bar, or a ranking of titles each played once, says nothing: the section is left out. Only where the member picked a period does a line say why nothing follows.
- **Every value can be read:** beside the bar, or on hover, keyboard focus and tap, and by screen readers in a table. A heat map is that table itself (`role="grid"`). A chart is one tab stop and moves with the arrow keys; Esc puts the value away.
- **Marks:** bars at most 36 px wide with 4 px rounded ends, 2 px between cells, a hairline as the base, no grid lines. Values show above the bright bar only.
- **Touch targets:** columns and cells are as wide as the chart allows instead of 44 px. A year's column is at least 24 px wide and 200 px high, with more years than fit the chart scrolls sideways; in the heat map a finger can slide to the cell.

## Components

shadcn/ui as the base (copied into `web/src/components/ui/`, restyled to these tokens), Radix primitives underneath (Dialog, AlertDialog, Tooltip, Tabs, ToggleGroup; not HoverCard, which is not keyboard-reachable). Starr components: `AppShell` (member and admin variants), `GlassMenu`, `Poster`, `CoverCard` (cover + state chip, no caption), `Swimlane`, `PreviewCard`, `InfoStrip`, `Hero`, `EntityTile`, `GenreTile`, `CategoryDot`, `StateChip` (driven by the one state table in `web/src/lib/states.ts`), `DetailView`, `Tracklist`, `ProviderSwitcher`, `DataTable`, `ConfirmDialog`, `Wizard`, `UndoToast`, `PrivateGateNotice`.

## Never

- Gradients, glow or glass as chrome decoration. Glass and edge fades belong to the phone's navigation layer alone.
- Color from a title outside that title's hero, overlay, scene page or tile.
- More than one Polaris action per view or focused context; gold on rows of equal rank.
- Category colors as large surfaces.
- Pure black, pure grey, Inter or system fallback as a design choice.
- Adult covers outside unlocked areas, not even blurred.
