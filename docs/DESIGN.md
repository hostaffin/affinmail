# AffinMail Design System

Version 1.6 — 2027-01-02
Scope: Webmail, Admin console (2087), Workspace Admin (2083). One system for all three. Every screen, component and state follows this file. If a screen needs something not defined here, add it here first, then build it. Nothing is styled ad hoc.

Design character: sharp, plain, professional. Flat surfaces, crisp 1px borders, restrained colour, strong grid, modest rounding. No gradients, no pill or blob shapes, no large shadows, no decorative illustration. Boldness is spent in one place only: the dark brand pane on login. Everything inside the product stays quiet and disciplined.

Reference: UISpell split sign-in pattern chosen by the owner, adapted to AffinMail. Guidance: Anthropic frontend-design skill and Vercel Web Interface Guidelines, installed in the workspace.

---

## 0. UI unslop — six mandatory steps

Every UI task, every screen, is audited against these six steps before it is called done. The report states which steps pass and which were fixed.

1. **Visual hierarchy.** Every view has one primary element (page title or the main value), secondary supporting text, and tertiary captions/meta. Size, weight and colour separate the three levels; nothing competes at the same level. One primary button per view.
2. **Icons, never emoji.** One stroke icon set (section 5, Icons), 1.8px stroke, 16/18/20px only. Emoji never appears in product UI, empty states or toasts.
3. **Semantic colour, 60-30-10.** Roughly 60% neutral surface/canvas, 30% text and borders, 10% or less accent and status colour. Colour means something (section 1) or it is not used. No decorative colour gradients; the only gradient allowed is the 1px hairline grid pattern on the login brand pane.
4. **8-point spacing grid.** Spacing is a multiple of 8 (section 3). Half-steps are allowed only where listed there.
5. **Fixed type scale.** Only the sizes in section 2. No random font sizes, ever.
6. **Liquid Glass only on floating elements.** Glass (translucent surface plus backdrop blur) is reserved for elements that float above content: modals, popovers, menus, toasts, floating bars. Everything in normal flow is flat and opaque. Glass text still meets WCAG AA contrast (4.5:1 body, 3:1 large) against the blurred backdrop at its lightest.

---

## 1. Colour tokens

Use tokens only. Never hardcode a hex value in a component.

### Light mode

| Token | Value | Used for |
|---|---|---|
| `--canvas` | `#FAFAFA` | Page background behind cards |
| `--surface` | `#FFFFFF` | Cards, sidebar, navbar, inputs, menus, modals |
| `--surface-muted` | `#F4F4F5` | Table header, hover rows, inset panels, code blocks |
| `--border` | `#E4E4E7` | Every 1px border and divider |
| `--border-strong` | `#D4D4D8` | Input hover border, scrollbar thumb |
| `--text` | `#09090B` | Headings, body, values |
| `--text-secondary` | `#52525B` | Subheadings, descriptions |
| `--text-muted` | `#71717A` | Captions, placeholders, table headers, timestamps |
| `--primary` | `#18181B` | Primary button background, active nav indicator, checkbox checked |
| `--primary-text` | `#FFFFFF` | Text on primary |
| `--primary-hover` | `#27272A` | Primary button hover |
| `--accent` | `#2563EB` | Links, selected row marker, unread dot, focus-adjacent info only |
| `--accent-soft` | `#EFF6FF` | Selected nav item, selected row, info banner background |
| `--success` | `#10B981` | Online, healthy, delivered, verified. Status only, never decoration |
| `--success-soft` | `#ECFDF5` | Success banner and badge background |
| `--success-text` | `#065F46` | Success text on soft/white (7.3:1). `--success` itself is for dots, icons and charts only — at 2.5:1 it never carries text |
| `--warning` | `#D97706` | Degraded, quota near limit, DKIM missing |
| `--warning-soft` | `#FFFBEB` | Warning banner and badge background |
| `--warning-text` | `#92400E` | Warning text on soft/white (6.8:1). `--warning` itself is for icons and meters only — at 3.1:1 it never carries text |
| `--danger` | `#DC2626` | Errors, destructive actions, bounced, suspended |
| `--danger-soft` | `#FEF2F2` | Error banner, error field background tint, danger badge |
| `--danger-text` | `#B91C1C` | Error text on soft/white (5.9:1). `--danger` on `--danger-soft` is 4.4:1, below AA for body text |
| `--brand-pane` | `#09090B` | Login brand pane, nothing else |
| `--brand-pane-border` | `rgba(255,255,255,0.12)` | Borders on the brand pane |
| `--focus-ring` | `rgba(24,24,27,0.08)` | The single focus ring, 3px |
| `--focus-ring-danger` | `rgba(220,38,38,0.10)` | Focus ring on an error field |

### Dark mode

| Token | Value |
|---|---|
| `--canvas` | `#09090B` |
| `--surface` | `#101012` |
| `--surface-muted` | `#18181B` |
| `--border` | `rgba(255,255,255,0.10)` |
| `--border-strong` | `rgba(255,255,255,0.18)` |
| `--text` | `#FAFAFA` |
| `--text-secondary` | `#A1A1AA` |
| `--text-muted` | `#8E8E96` |
| `--primary` | `#FAFAFA` |
| `--primary-text` | `#09090B` |
| `--primary-hover` | `#E4E4E7` |
| `--accent` | `#60A5FA` |
| `--accent-soft` | `rgba(37,99,235,0.16)` |
| `--success` | `#34D399` |
| `--success-text` | `#6EE7B7` |
| `--warning` | `#FBBF24` |
| `--warning-text` | `#FCD34D` |
| `--danger` | `#F87171` |
| `--danger-text` | `#FCA5A5` |
| `--focus-ring` | `rgba(250,250,250,0.14)` |

Dark mode sets `color-scheme: dark` on the root so scrollbars and native controls match. Native `select` always gets explicit background and text colour.

### Colour rules

- Black is the only primary action colour in all three panels. Blue is never a button.
- Emerald means healthy or verified. Amber means attention. Red means error or destructive. No other status colours.
- Colour never carries meaning alone. Every status also has text.
- Text contrast is at least 4.5:1 (WCAG AA), 3:1 for large text and meaningful icons. Muted text is for captions only, never body copy. Placeholder text uses `--text-muted` (4.8:1 on white), never lighter.
- 60-30-10: about 60% of any view is neutral canvas/surface, 30% is text and borders, 10% or less is accent/status. If colour is covering more than a tenth of the screen, it has stopped meaning anything.
- Status colour as text always uses the `-text` token. The base status token is for dots, icons, meters and chart lines.

---

## 2. Typography

One family everywhere: system sans stack. No web fonts on login. Inside the product the same stack applies so login and panels feel like one product. Monospace is only for code, keys, tokens, IPs and DNS records — never for labels, headings or body text.

**One type scale, all three panels: 11 / 12 / 13 / 14 / 16 / 20 / 24px. Weights 400 / 500 / 600 / 700 only.** No fractional sizes, no 15/18/22/26px. Tailwind's `lg`/`xl`/`2xl`/`3xl` and DaisyUI defaults are pinned to this scale in `tailwind.config.js`, and the plain-HTML Workspace Admin uses the same values, so no panel can drift.

`-apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, "Helvetica Neue", Arial, sans-serif`

| Role | Size / weight / line-height | Tracking | Used for |
|---|---|---|---|
| Display | 24px / 600 / 1.2 | -0.02em | Login headline, brand pane quote is 24px / 400 / 1.35 |
| Page title | 20px / 600 / 1.3 | -0.01em | Panel page heading, one per page |
| Section title | 16px / 600 / 1.4 | 0 | Card heading, modal heading |
| Body | 14px / 400 / 1.55 | 0 | Default text, table cells, nav items |
| Body strong | 14px / 500 / 1.55 | 0 | Row titles, sender names, values |
| Small | 13px / 400 / 1.5 | 0 | Subheadings, descriptions, secondary cell text |
| Label | 12px / 500 / 1.4 | 0 | Form labels above fields |
| Caption | 12px / 400 / 1.45 | 0 | Timestamps, hints, footer text |
| Table header | 11px / 500 / 1.4 | 0.04em, uppercase | Column headers only |
| Mono | 13px / 400 / 1.5 | 0 | IPs, message IDs, DNS records, API key prefixes, log lines |

Rules:

- Sentence case everywhere. Headings and buttons are not Title Case, labels are not all caps except table headers.
- Numbers in columns and comparisons use tabular figures.
- Line length stays under 80 characters in prose blocks.
- Loading text ends with an ellipsis character. Counts use numerals.
- Button labels name the action exactly: "Save changes", "Create mailbox", "Delete domain". Never "Submit" or "Continue" alone.
- Errors say what went wrong and how to fix it, in plain words, next to the field.

---

## 3. Spacing, radius, elevation

Spacing follows the 8-point grid: 8, 16, 24, 32, 40, 48, 64. Layout spacing — page padding, section gaps, card padding, form gaps — is always a multiple of 8.

Half-steps (4, 12, 20) are allowed only inside components, where 8 would break alignment: icon-to-label gaps (8 or 12), input horizontal padding (12), label-to-field and field-to-hint (6, the one sub-4 exception, so labels sit with their field), badge padding, table cell padding (10px vertical keeps row density; horizontal stays 16). No other values.

- Card padding: 24px. Modal padding: 24px. Page padding: 24px desktop, 16px mobile.
- Gap between page sections: 24px. Gap between cards in a grid: 16px.
- Form field gap: 16px. Label to field: 6px. Field to hint or error: 6px.
- Sidebar item padding: 8px 12px (12 = component half-step). Table cell padding: 10px 16px.

Radius — one scale, all three panels (owner direction 2027-01-02):

- Badges, chips, tags: 6px (squared, never pill).
- Inputs, buttons, selects, textareas, nav items, icon buttons, menus: 8px.
- Cards, modals, banners: 12px.
- Checkbox: 4px (owner eyeball 2027-01-02; squircle look removed).
- Full (9999px) only where the shape itself is round: avatars, status dots, progress/usage bars, spinners, the login brand rings, and the compose FAB.
- Nothing else gets a radius. No 10px, 16px or 24px rounding anywhere. Tailwind's radius scale and DaisyUI's `--rounded-box/--rounded-btn/--rounded-badge` variables are pinned to these values.

Elevation:

- Cards: 1px border, no shadow.
- Menus, popovers, modals, toasts and floating bars are the only floating elements, and the only place Liquid Glass may appear: translucent surface (85-92% opacity) plus `backdrop-filter: blur(12px) saturate(1.4)`, 1px border, one soft shadow `0 8px 24px rgba(9,9,11,0.08)`. Text on glass meets AA against the lightest possible backdrop; when in doubt, raise opacity, never lower contrast. Browsers without backdrop-filter get the opaque surface.
- Nothing in normal flow is glass: cards, sidebar, navbar, tables and forms are flat and opaque. No blur, no translucency, no decorative gradient.
- Sticky navbar and table header: bottom border only, no shadow.

Motion (owner rule, 2027-01-01: nothing moves hard; every movement is smooth):

- Tokens: `--motion-fast: 150ms`, `--motion-base: 200ms`, `--motion-slow: 300ms`, one easing `--ease-out: cubic-bezier(0.22, 1, 0.36, 1)`. No other durations or curves.
- Movement animates `transform` and `opacity` only. Colour, border and shadow fades are `--motion-fast`. Never `transition: all`; list properties.
- Sidebar drawer (mobile): always mounted, slides in/out on `translateX` over `--motion-slow`, backdrop fades with it, Escape and backdrop click close, body scroll locks while open, focus returns to the opener. Desktop collapse animates width over `--motion-slow`.
- Modal: backdrop fades `--motion-base`, panel pops (fade + 4px rise + scale 0.98) on desktop and rises as a bottom sheet on mobile. Menu/popover: fade + 4px rise. Toast: fade + 8px rise. Compose: sheet rise `--motion-slow`, minimise/maximise transition size and position smoothly.
- Accordion/collapse: `grid-template-rows: 0fr -> 1fr` over `--motion-slow`, chevron rotates. Tab/page switch: one subtle fade + 4px rise, `--motion-base`. No section entrance choreography beyond that.
- Buttons press to `scale(0.98)`. Hover/focus states fade, never snap.
- `prefers-reduced-motion` disables all of it.

---

## 4. Layout

### Login, all three panels

- Desktop 1024px and up: 50/50 split, minimum height 100dvh. Dark brand pane on the **left**, login form on the **right** (owner direction 2027-01-01).
- Right pane, form: surface background. Top row holds logo plus panel name. Form is vertically centred, max-width 360px. Bottom row holds copyright plus Privacy, Terms, Help.
- Left pane, brand: `--brand-pane` background, 72px grid at 5% opacity, three concentric rings in 1px low-opacity white strokes, no gradients. Top holds two outline pills, first with an emerald dot naming the panel, second naming the role. Middle holds the quote at 24px/1.35, maximum three lines, with a 36px circular avatar, name and role. Bottom holds one highlight card with a mini line chart in emerald.
- Below 1024px the brand pane hides and the form fills the screen. Form padding 24px, max-width 360px centred.
- Each panel is labelled three ways: logo row panel name, headline, and brand pills. Webmail says "Welcome back". Admin says "Admin sign in". Workspace Admin says "Workspace admin sign in".
- No social buttons. AffinMail has no social login, so none is shown.

### Product shell, admin console and Workspace Admin

- Sidebar: 248px wide, surface background, right border. Logo and panel name at top, grouped nav in the middle, health or account footer at the bottom.
- Navbar: 56px tall, surface background, bottom border. Page title left, search or actions right. Sticky.
- Content: canvas background, max-width 1200px, 24px padding. Page title 20px with a 13px secondary description under it, primary action top right.
- Below 1024px the sidebar collapses to icons at 64px. Below 768px it becomes a top bar with a menu button opening a drawer. Content padding 16px.

### Webmail shell

- Top bar: 56px, surface, bottom border. Logo left, search centred max-width 560px, account right.
- Folder rail: 232px, surface, right border. Compose button at top, folders, labels, storage meter at the bottom.
- Message list: 380px column, right border, rows separated by 1px borders.
- Reading pane: fills the rest, surface background.
- Below 1024px list and reading pane stack, one visible at a time with a back action. Below 768px the folder rail becomes a drawer.

---

## 5. Components

Every component below is built once as a shared component and reused in all three panels. Copy-pasted variants are not allowed.

### Button

- Heights: default 40px, small 32px, large 44px. Padding 0 16px, small 0 12px. Radius 8px. Font 14px/500, small 13px/500.
- Primary: `--primary` background, `--primary-text` text. Hover `--primary-hover`. One primary button per view.
- Secondary: surface background, 1px border, text colour. Hover surface-muted.
- Ghost: transparent, text-secondary. Hover surface-muted and text colour. For toolbar and row actions.
- Danger: danger background, white text, only inside a confirmation. Danger ghost for row delete actions: transparent, danger text, danger-soft hover.
- Icon button: 36px square, ghost style, 18px icon, always an `aria-label`.
- Disabled: 50% opacity, no pointer events. Loading: spinner replaces the label icon, label stays, button disabled. The submit button stays enabled until the request starts.
- Focus: the single focus ring from section 6. Hover always changes something visible.

### Input, select, textarea

- Height 40px, textarea minimum 96px. Radius 8px. Surface background, 1px border, 14px text, padding 0 12px.
- Label above the field, 12px/500, clickable, tied with `htmlFor`.
- Placeholder in text-muted, shows an example pattern and ends with an ellipsis where it is a prompt.
- Hover: border-strong. Focus: section 6. Error: danger border, error text 13px danger under the field, focus ring danger.
- Correct `type`, `name`, `autocomplete` and `inputmode` on every field. Email and username fields disable spellcheck. Paste is never blocked.
- Password fields have a show/hide icon button inside the right edge, with an `aria-label` that flips between Show password and Hide password.
- Autofill keeps the surface background and text colour in both modes. The browser never paints the field.
- Select matches input height and radius, with a chevron icon and explicit colours for dark mode.
- Search input: leading search icon, clear button appears when there is text, Escape clears.

### Checkbox, radio, switch

- Checkbox: 18px square, radius 5px, surface background, 1px border-strong. Checked: primary background, white check. Focus: single ring. The label and box share one hit target, minimum 40px tall row.
- Radio: 18px circle, same states, dot in primary.
- Switch: 36 by 20px track, full radius, border-strong off, primary on, 16px white thumb. Label beside it, whole row clickable.
- Native checkbox appearance is never shown.

### Card

- Surface background, 1px border, radius 12px, padding 24px, no shadow.
- Card heading 16px/600, description 13px secondary under it, actions top right or in a footer row separated by a top border.
- Stat card: caption label on top, 24px/600 value, 13px secondary detail under it. Status detail uses status colour plus text.
- Cards in a grid share height. Content never touches the card edge.

### Table

- Container card with no padding, overflow-x auto on small screens.
- Header row: surface-muted background, 11px uppercase muted headers, bottom border, sticky when the table scrolls.
- Rows: 14px, cell padding 10px 16px, bottom border, last row no border. Hover surface-muted. Selected row accent-soft with an accent marker.
- Numbers right-aligned with tabular figures. Actions right-aligned, ghost icon buttons, visible on hover and always on touch.
- Status cell: badge, never coloured text alone.
- Empty state inside the table area: 16px heading, 13px secondary line, one action if there is a next step.
- Loading state: skeleton rows in surface-muted, same row height, no spinner over the table.
- Pagination under the table: caption text left, secondary small buttons right.

### Sidebar navigation

- Group label: 11px/500 uppercase muted, 16px top margin, 6px bottom, 12px side padding.
- Item: 14px, padding 8px 12px, radius 8px, 18px icon, gap 10px. Default text-secondary. Hover surface-muted and text. Active accent-soft background, text colour, 500 weight, icon in accent.
- Count badge right-aligned: caption size, surface-muted background, full radius, padding 1px 7px. Zero counts are hidden.
- Footer: top border, health line or account row, caption text.
- The active item is always visible and matches the current page. Highlight never goes stale.

### Navbar and top bar

- 56px, surface, bottom border. Title 16px/600 left. Actions right with 8px gaps.
- Breadcrumb above the page title when depth needs it: 13px muted, separators are chevrons, current page in text colour.
- Sticky headers never cover a focused element. Scroll margin accounts for the 56px bar.

### Badge and pill

- Badge: 12px/500, full radius, padding 2px 8px, soft background with matching status text colour. Neutral badge uses surface-muted and text-secondary.
- Pill on the brand pane: outline style, brand-pane border, white text, emerald dot 6px for the panel pill.
- Badges state facts: Active, Suspended, Missing, Verified. No decorative badges.

### Banner and toast

- Banner: radius 12px, 1px border, soft status background, 14px text, icon left, dismiss right when dismissible. Admin SSO and service degraded use this.
- Toast: surface background, 1px border, radius 12px, one soft shadow, 14px text, bottom centre on mobile and bottom right on desktop. Announced with `aria-live="polite"`. Success toasts carry no icon colour beyond emerald check.
- Toast text matches the action name: "Mailbox created", "Message sent", "Draft saved".

### Modal and drawer

- Modal: surface, radius 12px, padding 24px, max-width 480px, 1px border, one soft shadow. Overlay `rgba(9,9,11,0.48)`.
- Heading 16px/600, description 13px secondary, body, footer actions right: secondary cancel, primary confirm. Destructive confirm is danger.
- Destructive actions always confirm in a modal or offer undo. Never immediate.
- Escape closes, focus traps inside, focus returns to the opener. Overscroll contained.
- Drawer on mobile: full height, 300px wide, surface, same heading and action rules.

### Menu and popover

- Surface, radius 12px, 1px border, one soft shadow, padding 6px. Items 14px, padding 8px 10px, radius 8px, hover surface-muted. Danger item in danger text.
- Keyboard: arrows move, Enter selects, Escape closes and returns focus.

### Tabs

- Underline style. Tab 14px/500, padding 10px 2px, gap 24px, bottom border on the strip. Active tab text colour with a 2px primary underline. Inactive text-muted, hover text.
- Tabs reflect state in the URL where the page is linkable.

### Empty, loading and error states

- Empty: centred in its area, 16px/600 heading, 13px secondary line saying what will appear or what to do, one secondary action when useful. No illustration.
- Loading list: skeleton rows. Loading page: skeleton blocks matching the layout. Spinner only inside buttons and small inline waits.
- Error page or panel: what went wrong in plain words, one retry action. Never a blank white page. The app root has an error boundary with a reload action.

### Avatar

- 36px circle in lists and attribution, 28px in dense rows, 44px on profile. Initials in 13px/500 on surface-muted, or the photo when one exists.
- Presence dot, when used, is emerald with a 2px surface ring at the bottom right.

### Progress and quota meter

- Track 6px, full radius, surface-muted. Fill primary normally, warning from 80%, danger from 95%.
- Label row above: caption left, tabular value right.

### Icons

- One icon set, stroke style, 1.8px stroke, sizes 16, 18 and 20px only. No emoji anywhere in product UI. Decorative icons are hidden from assistive tech. Icon-only buttons always carry an `aria-label`.

---

## 6. Focus and interaction rules

- Exactly one focus indicator on every interactive element: border turns primary colour and a 3px ring in `--focus-ring` appears. Browser outline off, framework ring off, no double indicator ever.
- Focus-visible for keyboard. Clicking a field shows the same single ring because the field is being edited. Buttons show the ring on keyboard focus, not on mouse click.
- Compound controls use focus-within so the whole control shows one ring.
- Hover increases contrast. Active presses darken one step. Disabled is 50% opacity with no hover change.
- Touch targets minimum 40px. `touch-action: manipulation` on interactive elements. Tap highlight colour set intentionally.
- Every interactive element is a real button or link. No clickable divs. Keyboard handlers on anything custom.
- Async updates announce politely. Form errors focus the first error field on submit.
- Unsaved changes warn before navigation.

---

## 7. Panel identity

Same system, three labels. Identity comes from words, not from different colours or layouts.

| | Webmail | Admin console | Workspace Admin |
|---|---|---|---|
| Login headline | Welcome back | Admin sign in | Workspace admin sign in |
| Brand pills | Webmail, Secure mailbox | Admin console, Server control | Workspace Admin, Domain owner |
| Sidebar or rail footer | Storage meter | Service health, 3 of 3 | Domain and owner |
| Primary action example | Compose | Add domain | Create mailbox |

---

## 8. Responsive breakpoints

- 1280px and up: full layout.
- 1024px to 1279px: sidebar icons only in panels, brand pane still shown on login, webmail list 340px.
- 768px to 1023px: login brand pane hidden, panel sidebar becomes drawer, webmail list and reading stack.
- Below 768px: single column, 16px page padding, modals become bottom sheets, buttons in form footers stack full width.
- Tables: every table sits in a scroll wrapper (`overflow-x: auto`, contained overscroll) with a minimum width (640px, 480px for small fit tables) so columns never crush; below 768px the first column sticks while scrolling sideways. The page itself never scrolls sideways. Low-priority columns may hide at small widths instead.
- Cards and stat grids: `minmax`/breakpoint stacking — stat cards two-up from 480px, one-up below; form grids stack below 640px; toolbars wrap, never clip.
- Webmail below 768px: list and reading pane are one column; opening a thread and going back cross-fades with the page-switch motion.
- Check 390px, 768px and desktop before calling any screen responsive. Report which widths were actually seen.

---

## 9. Copy rules

- Plain verbs, sentence case, second person, active voice.
- Name things by what the user understands: mailbox, domain, delivery. Not by internal system names.
- Empty screens invite action. Errors explain and direct. Neither apologises nor stays vague.
- One element, one job. No decorative labels, no eyebrow text above headings, no numbered markers unless the content is a real sequence.

---

## 10. Build rules

- Tokens live in one CSS file as custom properties. Components reference tokens, never raw hex.
- Shared components live in one place and are imported by webmail and admin. Workspace Admin replicates the same tokens and component styles exactly.
- Framework component classes are overridden completely or not used. Half-overridden classes cause double rings and wrong radii.
- Before any UI work is called done: audit against the six UI unslop steps (section 0) and report pass/fix per step; click every input, tick every checkbox, submit empty forms, check hover and focus, screenshot desktop and mobile widths, compare against this file.
- New pattern needed: add it to this file first with tokens, sizes and states, then build it once, then reuse it.

---

## 11. Favicon and organization branding

- Every surface ships the AffinMail favicon: SVG first (`/favicon.svg`, same blue A/envelope geometry as the logo), PNG fallback, ICO where supported, apple-touch-icon. Workspace Admin (2083) serves its own copies from `webmail/domain-panel/` because Caddy roots that port there, not in `dist`.
- Branding is per organization (per domain), Google Workspace style. Workspace Admin → Branding sets brand name (max 80 chars), logo (PNG/JPG/SVG, max 512 KB), favicon (PNG/JPG/SVG/ICO, max 512 KB) and footer text (max 300 chars). Empty fields keep AffinMail defaults; Reset removes the custom row entirely.
- Applied in webmail only after login (the domain is unknown before): header logo + brand name replace the AffinMail lockup, document title becomes "<brand> · Webmail", favicon swaps dynamically, footer text sits at the sidebar bottom above storage. Login pages always show AffinMail.
- Uploads are validated server-side (type, magic bytes, size, SVG script/event-handler rejection) and stored as data URLs in `domain_branding`; a domain session can only read/write its own row, and a webmail user can only read their own domain's row.
- Preview before save: logo/favicon previews plus a header/footer preview bar in Workspace Admin, using the same tokens, type scale and motion as every other card.

---

## 12. Login forms and password managers

- Every login form is a real `<form method="post">` with a `type="submit"` button. The identity field uses `name="username"` + `autocomplete="username"` (even when the identity is an email address), and the password field uses `name="password"` + `autocomplete="current-password"`.
- SPA sign-in (`preventDefault`, no page navigation) often never triggers Chrome's "Save password?" prompt by itself. After a successful login each surface therefore calls the Credential Management API (`navigator.credentials.store(new PasswordCredential({ id, password, name }))`), feature-detected and silent on failure or unsupported browsers. The prompt must appear before the panel replaces the login view, so the store call is awaited.
- Never log, persist or transmit the password anywhere else for this; the credential goes only to the browser's own password manager.

---

## 13. Tab titles, node identity and routing

- Only Server Admin identifies the node, WHM-style: tab title `[<hostname-first-label>] Server Admin · AffinMail` (e.g. `[s] Server Admin · AffinMail`), sidebar shows the full hostname with 1-minute load, and Overview carries a Server card (hostname, CPU, uptime, load 1/5/15, memory, disk; refreshes every 30s). Server info comes from the admin-authenticated `GET /api/v1/admin/server-info` only — never a public endpoint.
- Workspace Admin and webmail never show the hostname (clients do not need it). Their titles stay normal/branding-customized: `Workspace Admin · AffinMail` (section views `<Section> · Workspace Admin`), webmail `Webmail · AffinMail` or `<brand> · Webmail` when organization branding is set.
- Every section is a real URL in all three surfaces: Server Admin `/overview`, `/domains`, `/mailboxes`, …; Workspace Admin `/overview`, `/mailboxes`, `/aliases`, `/api-keys`, `/dkim`, `/branding`; webmail folder/page paths (`/inbox`, `/settings`, …). Page switches push history, back/forward works, refresh and deep links open the same section (Caddy SPA fallback on every port).

- Only Server Admin URLs carry a WHM cpsess-style security token after login (`/cpsess<random>/overview`): generated per login, bound to the session, invalid on logout/expiry, and required as the `X-AffinMail-Security-Token` header on panel API calls — the URL alone grants nothing. A wrong/old token returns to sign-in. Workspace Admin and webmail are client-facing and keep clean normal paths (no cpsess in the URL; the Workspace security token travels only in the API header, and old cpsess bookmarks redirect to the clean path). All surfaces send security headers (CSP with `frame-ancestors 'none'`, `X-Frame-Options: DENY`, nosniff, Referrer-Policy, HSTS, Permissions-Policy, Cross-Origin-Opener-Policy) from Caddy.
- Client-facing surfaces (Workspace Admin, webmail) never leak internal stack or node details: no mail-engine/database/cache/proxy product names, hostname, server IP, internal paths or versions in UI text, errors or client API responses — use generic words (mail service, spam filter, service status). Internal names belong in Server Admin only. (IMAP/SMTP setup instructions are exempt: clients need those.)

- Inner panels (2027-01-01 alignment): sidebar 248px in Server/Workspace Admin, folder rail same nav-item format in webmail (40px item, 8px 12px padding, 18px icon, 10px gap, accent-soft active with accent icon, section label 11px uppercase); cards 1px border, radius 12, no shadow, padding 24 (16 compact/mobile); content container max-width 1200px, padding 24 (16 mobile), section gap 24, card grid gap 16. Inner panels use the same tokens as login: black primary (blue only link/selected/unread), system sans, no web fonts, no hardcoded component hex. Liquid Glass (`.am-glass`) only on floating modal/menu/toast/popover.


## 14. Console density (2027-01-01 professional rework)

Server Admin and Workspace Admin inner pages follow admin-console density,
not marketing-card density:

- One divided stat strip per overview, never a row of equal stat cards with
  decorative icon chips. Label 12px muted, value 24px, sub 13px.
- No duplicate chrome: brand lives in the sidebar only; the top bar is a slim
  utility strip (section, health, refresh, theme, webmail). Sign out lives in
  the sidebar footer, once.
- Sidebar 232px, nav item 34-36px, counts are plain muted numbers; zero
  counts are hidden, warning counts keep a soft badge.
- Panels: radius 8px, header and table cells share the same 20px left edge.
  Section title 14px semibold. Table row actions are ghost/outline small
  buttons; never a primary button repeated per row. One primary per view.
- Status badges are squared (radius 6px) soft labels, not pills. Email
  addresses are medium text, not monospace; mono is for IPs, keys, DNS.
- Chart axis scales to the data (no fixed floor that flattens the line);
  hero numbers inside section cards are inline meta, not 24px display type.
- Empty states: small icon, 14px title, one line of direction. No icon circle.
