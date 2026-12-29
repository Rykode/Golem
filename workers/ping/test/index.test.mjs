import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { DatabaseSync } from "node:sqlite";
import { test } from "node:test";

import worker from "../src/index.js";

const schema = readFileSync(new URL("../schema.sql", import.meta.url), "utf8");

// Just enough of D1 over a real SQLite, so the Worker's SQL actually runs.
function fakeD1() {
  const db = new DatabaseSync(":memory:");
  db.exec(schema);
  return {
    prepare(sql) {
      const statement = db.prepare(sql);
      let args = [];
      return {
        bind(...values) {
          args = values;
          return this;
        },
        async run() {
          statement.run(...args);
          return { success: true };
        },
        async all() {
          return { results: statement.all(...args).map((row) => ({ ...row })) };
        },
      };
    },
  };
}

const env = (extra = {}) => ({ DB: fakeD1(), ADMIN_TOKEN: "t0ken", ...extra });
const good = { v: 1, first: true, month: true, platform: "windows", appVersion: "1.6.9" };

function ping(e, body, headers = { "content-type": "application/json" }) {
  return worker.fetch(
    new Request("https://x/ping", { method: "POST", headers, body: typeof body === "string" ? body : JSON.stringify(body) }),
    e,
  );
}

function read(e, query = "", token = "t0ken") {
  return worker.fetch(new Request(`https://x/admin/pings${query}`, { headers: { authorization: `Bearer ${token}` } }), e);
}

const today = () => new Date().toISOString().slice(0, 10);

test("pings add up per day, platform and version", async () => {
  const e = env();
  assert.equal((await ping(e, good)).status, 204);
  assert.equal((await ping(e, { ...good, first: false, month: false })).status, 204);
  assert.equal((await ping(e, { ...good, platform: "linux", first: false })).status, 204);
  const { rows } = await (await read(e)).json();
  assert.deepEqual(rows, [
    { day: today(), platform: "linux", app_version: "1.6.9", active: 1, new: 0, monthly: 1 },
    { day: today(), platform: "windows", app_version: "1.6.9", active: 2, new: 1, monthly: 1 },
  ]);
});

test("anything but the expected shape is refused and stores nothing", async () => {
  const e = env();
  const bad = [
    "nope",
    "null",
    "[]",
    { ...good, v: 2 },
    { ...good, first: 1 },
    { ...good, month: "yes" },
    { ...good, platform: "beos" },
    { ...good, appVersion: "made-up-string" },
    { ...good, appVersion: "1.6.9 <script>" },
    { ...good, appVersion: undefined },
  ];
  for (const body of bad) assert.equal((await ping(e, body)).status, 400, JSON.stringify(body));
  assert.equal((await ping(e, "x".repeat(600))).status, 413);
  assert.equal((await ping(e, good, { "content-type": "text/plain" })).status, 415);
  assert.deepEqual((await (await read(e)).json()).rows, []);
});

test("only plain release versions are accepted, so suffixes cannot add rows", async () => {
  const e = env();
  for (const appVersion of ["10.0.12", "unknown"]) assert.equal((await ping(e, { ...good, appVersion })).status, 204, appVersion);
  for (const appVersion of ["1.6.9-x1", "1.6.9+1", "2.0.0-beta.1"]) {
    assert.equal((await ping(e, { ...good, appVersion })).status, 400, appVersion);
  }
});

test("a database failure while reading is reported", async () => {
  const DB = { prepare: () => ({ bind() { return this; }, all: async () => { throw new Error("down"); } }) };
  assert.equal((await read(env({ DB }))).status, 503);
});

test("reading needs the token and is hidden until one is set", async () => {
  assert.equal((await read(env(), "", "wrong")).status, 401);
  assert.equal((await read(env(), "", "")).status, 401);
  assert.equal((await read(env({ ADMIN_TOKEN: undefined }))).status, 404);
});

test("reading can be limited to a range of days", async () => {
  const e = env();
  await ping(e, good);
  assert.equal((await (await read(e, "?from=2000-01-01&to=2000-01-31")).json()).rows.length, 0);
  assert.equal((await (await read(e, `?from=${today()}`)).json()).rows.length, 1);
  assert.equal((await read(e, "?from=yesterday")).status, 400);
});

test("other routes and methods are not found, and a missing database is reported", async () => {
  assert.equal((await worker.fetch(new Request("https://x/"), env())).status, 404);
  assert.equal((await worker.fetch(new Request("https://x/ping"), env())).status, 404);
  assert.equal((await ping({}, good)).status, 500);
});
