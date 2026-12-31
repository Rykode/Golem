// Removes Git credentials from a copy of the GodotHub data folder: node scrub_secrets.mjs <copy>
// Run it on copies only: it deletes and rewrites files in place.
import fs from 'node:fs'
import path from 'node:path'

// Each name also covers the siblings the app writes: .bak, .corrupt, .corrupt-<time> and .<name>.tmp.
const CREDENTIALS = /^\.?(git-credentials|git_auth\.json)(\..+)?$/
const SETTINGS = /^\.?settings\.json(\..+)?$/

function scrubSettings(file) {
  let data
  try {
    data = JSON.parse(fs.readFileSync(file, 'utf8').replace(/^\uFEFF/, ''))
  } catch {
    fs.rmSync(file) // it may still hold the token, and it cannot be edited safely
    return
  }
  if (!data?.github_token) return
  data.github_token = null
  fs.writeFileSync(file, JSON.stringify(data, null, 2))
}

function scrub(dir) {
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const file = path.join(dir, entry.name)
    if (CREDENTIALS.test(entry.name)) fs.rmSync(file, { recursive: true, force: true })
    else if (entry.isDirectory()) scrub(file)
    else if (SETTINGS.test(entry.name)) {
      if (entry.isFile()) scrubSettings(file)
      else fs.rmSync(file) // a link would be rewritten at its target
    }
  }
}

if (!process.argv[2]) throw new Error('usage: node scrub_secrets.mjs <copy of the data folder>')
scrub(process.argv[2])
