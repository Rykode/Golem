import { readdirSync, writeFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import { dirname, join } from 'node:path'

const root = join(dirname(fileURLToPath(import.meta.url)), '..', '..')
const locales = readdirSync(join(root, 'app/lib/i18n/json/dashboard'))
  .flatMap(file => /^dashboard_(.+)\.i18n\.json$/.exec(file)?.slice(1) ?? [])
  .sort()
const dates = [new Date(2026, 0, 5), new Date(2026, 10, 20), new Date(2031, 11, 31)]
const times = [new Date(2026, 0, 5, 0, 7), new Date(2026, 0, 5, 12), new Date(2026, 0, 5, 14, 30)]
const out: Record<string, unknown> = {}
for (const locale of locales) {
  const clock = new Intl.DateTimeFormat(locale, { hour12: true, hour: 'numeric', minute: '2-digit' })
  const hour = new Intl.DateTimeFormat(locale, { hour12: true, hour: 'numeric' })
  const weekDates = Array.from({ length: 7 }, (_, i) => new Date(2026, 0, 4 + i))
  const short = weekDates.map((d) => new Intl.DateTimeFormat(locale, { weekday: 'short' }).format(d).replace('.', ''))
  const weekdays = short.every((d) => d.length <= 3) ? short : weekDates.map((d) => new Intl.DateTimeFormat(locale, { weekday: 'narrow' }).format(d))
  out[locale] = {
    dates: dates.map((d) => new Intl.DateTimeFormat(locale).format(d)),
    months: Array.from({ length: 12 }, (_, i) => new Intl.DateTimeFormat(locale, { month: 'long' }).format(new Date(2026, i, 1))),
    weekdays,
    times12h: times.map(d => clock.format(d)),
    hours12h: times.map(d => hour.format(d).replace(/\s/g, '')),
  }
}
writeFileSync(join(root, 'app/test/fixtures/intl_dates.json'), JSON.stringify({ icu: process.versions.icu, cldr: process.versions.cldr, locales: out }, null, 1) + '\n')
console.log(`ICU ${process.versions.icu}, CLDR ${process.versions.cldr}`)
