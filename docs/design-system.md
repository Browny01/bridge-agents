# Bridge design system

Calm, neutral and rounded: strong type hierarchy (bold page titles, medium row titles, muted
descriptions), hairline borders, soft elevation, generous spacing and one restrained accent.
Dark and light are equal citizens; dark is the default.

## Where things live

| File                                       | What it holds                                                       |
| ------------------------------------------ | ------------------------------------------------------------------- |
| `packages/ui/src/tokens.css`               | All design tokens, both themes, and aliases for the older variables |
| `packages/ui/src/styles.css`               | Styles for the `@bridge/ui` primitives (`.ui-*`, `.button`)         |
| `packages/ui/src/primitives.tsx`           | Presentational React primitives                                     |
| `apps/bridge/src/redesign.css`             | Restyles existing app markup (chat, settings, panels, overlays)     |
| `apps/bridge/src/styles.css`, `polish.css` | Older layers, still loaded first; avoid adding new rules there      |

Load order (see `apps/bridge/src/main.tsx`): `styles.css` → `polish.css` → `@bridge/ui/tokens.css`
→ `@bridge/ui/styles.css` → `redesign.css`. New screens should only need the tokens and primitives.

## Theming

- `<html data-theme="dark|light">` is set by `App.tsx` from the Appearance setting; "System"
  follows `prefers-color-scheme` live. Tokens for dark sit on `:root`, light overrides on
  `:root[data-theme='light']`.
- `data-accent` (Graphite, Blue, Violet, Green, Amber, Rose) sets `--accent`; tokens read it through
  `--color-accent`. In light, green and amber are darkened so text and focus rings stay AA.
- A coloured accent tints your own message bubble (`--color-bubble-own`), as in the dark chat
  reference. Graphite keeps a neutral grey bubble.
- Older variables (`--bg`, `--panel`, `--card`, `--muted`, `--faint`, `--line`, `--hover`,
  `--selected`, `--bubble`, `--user-bubble`, `--composer` …) are aliases of the tokens, so code
  written before the design system follows the theme automatically. Prefer the `--color-*` names.

## Tokens

All sizes are rem-based through `--px` (1px at 100% "Interface size"), so they scale with that
preference. Write `calc(N * var(--px))` for one-off sizes.

**Colour** — surfaces: `--color-bg` (page), `--color-bg-subtle` (sidebars), `--color-surface`
(cards, inputs), `--color-surface-raised` (bubbles, chips, dark composer), `--color-surface-sunken`,
`--color-code-bg`; states: `--color-hover`, `--color-active` (selected pill, tracks),
`--color-overlay`; lines: `--color-border`, `--color-border-strong`; text: `--color-text`,
`--color-text-secondary` (descriptions), `--color-text-tertiary` (labels, hints),
`--color-text-inverse`; accent: `--color-accent`, `--color-accent-fg`, `--color-accent-soft`;
status: `--color-success|warning|danger|info` and `-soft` fills; `--color-mention`.

| Text tier on background  | Dark contrast | Light contrast |
| ------------------------ | ------------- | -------------- |
| `--color-text`           | 17.2 : 1      | 19.8 : 1       |
| `--color-text-secondary` | 7.4 : 1       | 6.3 : 1        |
| `--color-text-tertiary`  | 6.1 : 1       | 5.5 : 1        |

All three tiers stay at 4.5 : 1 or better (WCAG AA for body text) on every surface, hover and
active fill, in both themes.

**Type** — `--font-sans` (Inter, then system UI), `--font-mono`. Scale: `--text-2xs` 11 · `xs` 12 ·
`sm` 13 · `base` 14 · `md` 15 · `lg` 17 · `xl` 20 · `2xl` 24 · `3xl` 30. Weights
`--weight-regular|medium|semibold|bold`; `--leading-tight|snug|normal|relaxed`;
`--tracking-tight|display`.

Hierarchy: page title `3xl/bold/display tracking` · section label `sm/medium/secondary`, sentence
case (never uppercase) · row title `md/medium/text` · description `sm/secondary`.

**Space** — 4px grid: `--space-0-5` 2 · `1` 4 · `1-5` 6 · `2` 8 · `2-5` 10 · `3` 12 · `4` 16 · `5` 20 ·
`6` 24 · `8` 32 · `10` 40 · `12` 48 · `16` 64.

**Radius** — `--radius-xs` 6 · `sm` 8 · `md` 12 (controls, list items) · `lg` 16 (cards) · `xl` 20
(bubbles) · `2xl` 24 (composer, dialogs) · `full`.

**Elevation** — `--shadow-xs` (inputs, chips) · `sm` (cards) · `md` (composer, decision cards) · `lg`
(menus, dialogs) · `--shadow-inset`.

**Motion** — `--duration-fast|base|slow` (120/180/280ms), `--ease-standard`, `--ease-emphasized`.
`prefers-reduced-motion` and the "Reduce animation" setting both turn transitions and animations
off globally.

**Focus** — `--focus-ring-color`, `--focus-ring`. Every interactive element shows a 2px accent
outline on `:focus-visible`; fields use a soft 3px accent halo.

**Controls** — `--control-h-sm` 28 · `--control-h` 36 · `--control-h-lg` 44. Touch screens keep
38px icon buttons.

## Primitives (`@bridge/ui`)

| Component       | Use                                                                              |
| --------------- | -------------------------------------------------------------------------------- |
| `Button`        | `variant`: `primary` (accent), `secondary` (outlined surface), `ghost`, `danger` |
| `IconButton`    | Square icon button with a tooltip; `label` is the accessible name                |
| `SearchField`   | Rounded search input with leading glyph, clear button, Escape clears             |
| `SegmentedTabs` | Pill track of ARIA tabs with arrow-key navigation; caller owns the panels        |
| `Card`          | Rounded bordered surface; `inset` drops padding for row lists                    |
| `Section`       | Muted sentence-case label (and optional description) above a card                |
| `Row`           | Title + description on the left, control on the right                            |
| `ListItem`      | Nav/list button: icon, label, trailing; `selected` gives the soft grey pill      |
| `Badge`         | Small status label; `tone`: neutral, accent, success, warning, danger            |
| `Chip`          | Pill tag with a muted `prefix` (`owner/ name`); `ghost` for "+ Add" chips        |
| `Divider`       | Hairline; with `label` a centred divider (`tone="accent"` for "new messages")    |
| `Avatar`        | Round image, emoji or initials, `sm`/`md`/`lg`                                   |
| `ProgressBar`   | Thin determinate bar (0..1); plain `<progress>` elements get the same look       |
| `Kbd`           | Keyboard key; plain `<kbd>` gets the same look                                   |

Settings rows built with `settings-ui.tsx` (`Group`, `Row`, `Toggle`, `Segmented`, `Slider`) use the
`.s-group`, `.s-card`, `.s-row` classes; `redesign.css` gives them the same look as `Section`,
`Card inset` and `Row`, so both can be mixed.

## Settings

Settings is its own full surface, modelled on a system settings window. While it is open the agent
list is hidden; "Back to app", the close button and Esc (outside a field) return to the chat.

```
┌ frame: 1px --settings-frame-border, --settings-frame-radius (20) ──────────────────────────┐
│ sidebar (--settings-sidebar-w 272, --settings-sidebar-bg)  │ content (--settings-content-bg) │
│ ← Back to app                                               │  Title (27 / semibold)          │
│ [ Search settings... ]  (--settings-search-h 44)           │  one-line grey lead             │
│ Personal ← group label (sm, --settings-group-label)        │  Section label (sm, grey)       │
│ ▢ Bridge Account   ← item 40 high, radius 10               │ ┌ card (--card-radius-lg 16) ┐  │
│ ▣ Appearance       ← active: --settings-nav-active pill    │ │ Title            [control] │  │
│ Agents · Workspace                                          │ │ description      ────────── │  │
└─────────────────────────────────────────────────────────────┴─────────────────────────────────┘
```

- **Nav** — groups `Personal` (Account, Appearance, Shortcuts), `Agents` (Connections, Skills &
  tools, MCP servers, Memory, Routines & tasks), `Workspace` (Usage, Activity, Diagnostics, About).
  Icons are 18px outline at 1.5 stroke. The active item is a filled grey pill with near-black text,
  never the accent colour. The search filters by label, group and keywords; Enter opens the first
  match; clearing it (button or Esc) keeps focus in the field.
- **Page** — `h2` title, optional `.s-lead`, then `Group`s: a section label above one `.s-card`
  holding `Row`s. Rows pad `--row-pad-y`/`--row-pad-x` (18/20); dividers (`--settings-divider`) are
  inset by the row padding on both sides so they never touch the card edge. Title `md/medium`,
  description `base/--settings-row-desc` (wraps rather than truncating), control right-aligned.
- **Rows with an icon** (`.s-row-icon`, 36px rounded tile) list connections and platforms: name,
  one-line description, then a status `Badge`/`platform-badge` and a `Connect` button. Forms open
  inline under their row (`.s-row-expand`) instead of in a separate card.
- **Toggles** — the small 36×20 pill switch (`input.switch`); on uses the accent.
- **Phones (< 760px)** — the frame drops its border; the sidebar is the first screen (big "Settings"
  title, chevrons on items). Choosing a section pushes its page with an "All settings" back button;
  focus follows the swap. Code that deep-links to a section sets `settingsList: false`.
- **Dark mode** — the sidebar sits one step lighter than the content (`#161618` on `#111113`),
  borders are 7–8% white hairlines, and every grey above meets WCAG AA on its own fill.

## Patterns

- **Grouped settings card** — see [Settings](#settings): a section label, then a card of `Row`s with
  inset dividers. `Section` + `Card inset` + `Row` from `@bridge/ui` give the same look elsewhere.
- **Links** — `--color-link` (`#1a6f96` light, `#5fb6dc` dark) is ≥ 4.5:1 on the page and on both
  bubble fills; a coloured accent replaces it. `design.spec.ts` checks chat links in both themes.
- **Message bubbles** — own messages: `--color-bubble-own`, radius `xl` with a small `xs` tail
  corner. Assistant replies are flat by default; with "Message bubbles" on they become soft cards.
- **Quotes and reply chips** — 2px left bar, secondary text.
- **Tool activity** — bordered chip with name, status `Badge`, and an expandable detail card.
- **Decision cards** (approvals, questions) — `surface`, `radius-xl`, `shadow-md`.
- **Composer** — desktop: a card with the text on top and controls in a row below (attach menu left,
  mic/send right, round send button). Phones: a single pill. DOM order is the Tab order: message,
  then attach/tools, then send; nothing uses a positive `tabindex`.
- **Overlays** — menus and dialogs on `surface`, `border`, `shadow-lg`; overlay `--color-overlay`
  with a light blur; tooltips invert (text colour background).

## Adding UI

1. Reach for a primitive first; compose before writing CSS.
2. If you need CSS, read tokens only — no raw hex values, px sizes or uppercase labels.
3. Check both themes and a phone width (Playwright's `mobile` project) before sending a PR.

## Not built yet (from the references)

These appear in the design references but Bridge has no data or feature for them yet, so they are
not implemented: message reactions, @mention chips, an unread "new messages" marker, a shared-files
list, channel nesting, agent capability levels, usage heatmaps and sparklines, and an agent diary.
`Divider`, `Chip`, `Avatar` and `ProgressBar` are ready for them when the data exists.
