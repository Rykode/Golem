# ping

Cloudflare Worker behind GOLEM's anonymous daily ping. It keeps daily totals in a D1 database,
split by operating system and app version. There is no row per user, no ID and no IP address.

## What the app sends

`POST /ping`, at most once per UTC day per install:

```json
{ "v": 1, "first": false, "month": true, "platform": "windows", "appVersion": "1.6.9" }
```

Only release builds with a version (`APP_VERSION`) send it, and the version must be `X.Y.Z`.

`first` is true on an install's first ever ping, `month` on its first ping of a calendar month.

## Deploy

```
cd workers/ping
npx wrangler d1 create golem-ping          # paste the database_id into wrangler.toml
npx wrangler d1 execute golem-ping --remote --file schema.sql
npx wrangler deploy
npx wrangler secret put ADMIN_TOKEN        # a long random string you keep
```

The app sends to `pingEndpoint` in `app/lib/ping/usage_ping.dart`.

## Read the numbers

`GET /admin/pings` with `Authorization: Bearer <ADMIN_TOKEN>`, optionally `?from=2027-01-01&to=2027-01-31`.
It answers `{"rows": [{"day", "platform", "app_version", "active", "new", "monthly"}]}`.
Until the secret is set the route answers `404`.

In PowerShell:

```
Invoke-RestMethod https://<worker-url>/admin/pings -Headers @{ Authorization = "Bearer <ADMIN_TOKEN>" } | Select-Object -ExpandProperty rows | Format-Table
```

- Daily users: sum of `active` for a day.
- Monthly users: sum of `monthly` over a calendar month.
- Installs ever: sum of `new` over all days.

These count installs, not people, and anyone can send a fake ping.

## Test

`node --test`
