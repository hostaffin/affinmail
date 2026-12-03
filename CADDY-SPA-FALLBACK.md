# Caddy SPA fallback for the AffinMail webmail (real URL routing)

The webmail is a single-page app (see `webmail/dist/index.html`). Client routes
such as `/inbox`, `/sent`, `/drafts`, `/inbox/<message-id>`, `/calendar`,
`/contacts` and `/settings/<section>` do not exist as files on disk. The web
server must therefore serve the SPA entry `webmail/dist/index.html` for those
paths while continuing to proxy the real API prefixes.

This document records the exact Caddyfile rule to apply to **two** site blocks:

- **`:443`** (and the host / nip.io aliases in the same block) — the customer webmail.
- **`:2087`** — the admin control panel.

The **`:2083`** standalone panel block is **out of scope** for this change and
must be left exactly as it is.

---

## The rule (exact lines)

Place this inside the `:443` site block and inside the `:2087` site block,
**before** the `/api/*`, `/jmap*` and `/ws*` `handle` blocks:

```caddyfile
# SPA fallback for client-side routes: rewrite any non-API path that is not a
# real file to the SPA entry, so refreshing / deep-linking a client route works.
@spa {
	not path /api/* /jmap* /ws*
	not file
}
rewrite @spa /index.html

root * {$WEBMAIL_ROOT:/opt/affinmail/webmail/dist}
file_server
```

`$WEBMAIL_ROOT` is already defined for this stack and defaults to
`/opt/affinmail/webmail/dist`; keep whatever root the block already uses.

The `root` directive only needs to be present once per block. If the block
already sets `root * ...`, do not add a second one — just add the `@spa`
matcher and the `rewrite`.

---

## Why the matcher excludes the API prefixes

Caddy applies directives in a fixed order, not in the order they appear in the
file. `try_files` (which is a shortcut for a `file` matcher plus a `rewrite`)
runs **before** `handle`
(<https://caddyserver.com/docs/caddyfile/directives#directive-order>).

A bare, unscoped `try_files {path} /index.html` would therefore rewrite
`/api/...`, `/jmap...` and `/ws...` requests to `/index.html` **before** the
`reverse_proxy` `handle` blocks get a chance to run, breaking the mail API.

The `@spa` matcher above prevents that: it only matches when the path is **not**
one of the proxied API prefixes **and** no file exists at the requested path.
Everything under `/api/*`, `/jmap*` and `/ws*` is left untouched and reaches its
`reverse_proxy` handler.

### Equivalent form

If you prefer to keep the `try_files` spelling, it must be wrapped in a
catch-all `handle` so it is mutually exclusive with the API handles:

```caddyfile
handle /api/* {
	reverse_proxy 127.0.0.1:8080 { ... }
}

# Catch-all: only reached for paths not claimed by the handle blocks above.
handle {
	root * {$WEBMAIL_ROOT:/opt/affinmail/webmail/dist}
	encode zstd gzip
	try_files {path} /index.html
	file_server
}
```

Both forms are correct. Use one, not both.

---

## :2083 (untouched)

The `:2083` standalone panel block is **not** changed by this task. Do not add
the `@spa` matcher, do not change its `root`, `try_files` or handlers. Lily's
deploy step applies the rule above to `:443` and `:2087` only.

---

## Deploy note

This file is documentation only. Editing `/etc/caddy/Caddyfile` and reloading
Caddy is Lily's deploy step, not part of this change.
