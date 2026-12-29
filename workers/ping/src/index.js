// Counts the app's anonymous daily ping. Only daily totals are stored: no ID, no IP address.
const MAX_BODY_BYTES = 512;
const PLATFORMS = new Set(["windows", "macos", "linux"]);
// Only the X.Y.Z a release build reports. There is no rate limit, so free-text suffixes would add rows.
const VERSION_RE = /^(?:unknown|\d{1,3}\.\d{1,3}\.\d{1,3})$/;
const DAY_RE = /^\d{4}-\d{2}-\d{2}$/;

function json(status, body) {
  return new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });
}

async function handlePing(request, env) {
  if (!(request.headers.get("content-type") || "").toLowerCase().startsWith("application/json")) {
    return json(415, { error: "unsupported_media_type" });
  }
  const raw = await request.text();
  if (raw.length > MAX_BODY_BYTES) return json(413, { error: "too_large" });

  let data;
  try {
    data = JSON.parse(raw);
  } catch {
    return json(400, { error: "invalid_json" });
  }
  if (
    !data || typeof data !== "object" || data.v !== 1 ||
    typeof data.first !== "boolean" || typeof data.month !== "boolean" ||
    !PLATFORMS.has(data.platform) ||
    typeof data.appVersion !== "string" || !VERSION_RE.test(data.appVersion)
  ) {
    return json(400, { error: "invalid_payload" });
  }

  try {
    await env.DB
      .prepare(
        "INSERT INTO pings (day, platform, app_version, active, new, monthly) VALUES (?, ?, ?, 1, ?, ?) " +
          "ON CONFLICT (day, platform, app_version) DO UPDATE SET " +
          "active = active + 1, new = new + excluded.new, monthly = monthly + excluded.monthly",
      )
      .bind(new Date().toISOString().slice(0, 10), data.platform, data.appVersion, data.first ? 1 : 0, data.month ? 1 : 0)
      .run();
  } catch {
    return json(503, { error: "storage_failed" });
  }
  return new Response(null, { status: 204 });
}

async function sha256(text) {
  return new Uint8Array(await crypto.subtle.digest("SHA-256", new TextEncoder().encode(text)));
}

// Compares hashes, so the time taken says nothing about how much of the token was right.
async function sameToken(a, b) {
  const [ha, hb] = await Promise.all([sha256(a), sha256(b)]);
  return ha.reduce((diff, byte, i) => diff | (byte ^ hb[i]), 0) === 0;
}

async function handleRead(request, env, url) {
  if (!env.ADMIN_TOKEN) return json(404, { error: "not_found" });
  const header = request.headers.get("authorization") || "";
  const token = header.startsWith("Bearer ") ? header.slice(7) : "";
  if (!token || !(await sameToken(token, env.ADMIN_TOKEN))) return json(401, { error: "unauthorized" });

  const from = url.searchParams.get("from") || "0000-00-00";
  const to = url.searchParams.get("to") || "9999-99-99";
  if (![from, to].every((day) => DAY_RE.test(day))) return json(400, { error: "invalid_range" });

  try {
    const { results } = await env.DB
      .prepare(
        "SELECT day, platform, app_version, active, new, monthly FROM pings " +
          "WHERE day >= ? AND day <= ? ORDER BY day, platform, app_version",
      )
      .bind(from, to)
      .all();
    return json(200, { rows: results });
  } catch {
    return json(503, { error: "storage_failed" });
  }
}

export default {
  async fetch(request, env) {
    const url = new URL(request.url);
    const route = `${request.method} ${url.pathname}`;
    if (route !== "POST /ping" && route !== "GET /admin/pings") return json(404, { error: "not_found" });
    if (!env.DB) return json(500, { error: "not_configured" });
    return route === "POST /ping" ? handlePing(request, env) : handleRead(request, env, url);
  },
};
