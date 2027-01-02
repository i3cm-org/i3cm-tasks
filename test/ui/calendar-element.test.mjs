// Component test of <tasks-calendar> with the frame's minimal DOM and fake api (no browser):
//   I3CM_FRAME_UI=<frame>/ui TZ=Europe/Berlin node --experimental-strip-types --import ./test/ui/frame-hook.mjs --test test/ui/*.test.mjs
// Skipped without I3CM_FRAME_UI.
import { test } from "node:test";
import assert from "node:assert/strict";
import path from "node:path";
import { pathToFileURL } from "node:url";

const ui = process.env.I3CM_FRAME_UI;
const skip = ui ? false : "set I3CM_FRAME_UI to the frame's ui/ directory";

// one DOM for all tests: elements of a second DOM would not count as nodes of the first
const { installDom, settle } = ui ? await import(pathToFileURL(path.join(ui, "lib", "testing.js")).href) : {};
installDom?.();

async function setup(routes) {
  const { translator, ApiError } = await import("@i3cm/ui");
  // answers by method and full path; an answer with status >= 400 rejects with ApiError, as the frame's api does
  const fakeApi = (handler) => async (p, init = {}) => {
    const r = handler({ method: init.method ?? "GET", path: p, body: init.body ? JSON.parse(init.body) : undefined }) ?? { status: 404, body: { error_id: "object.not_found" } };
    if ((r.status ?? 200) >= 400) throw new ApiError(r.status, r.body);
    return { ok: true, status: 200, json: async () => r.body };
  };
  const { CalendarElement, objectAddress } = await import("../../i3cm/ui/calendar.ts");
  if (!customElements.get("tasks-calendar")) customElements.define("tasks-calendar", CalendarElement);
  const c = document.connect(document.createElement("tasks-calendar"));
  c.anchor = new Date(2026, 11, 15);
  Object.assign(c, { api: fakeApi(routes), context: null, lang: "en", theme: "light", t: translator({}, "en") });
  // the list and batch requests, then the drawing
  for (let i = 0; i < 5; i++) await settle();
  return { c, objectAddress };
}

const walk = (e, out = []) => { for (const k of e.children ?? []) if (typeof k === "object") { out.push(k); walk(k, out); } return out; };

test("the month shows every day of its weeks and links each entry to its object", { skip }, async () => {
  const due = "/v1/types/tasks%3ATask/objects?attr=due&from=2026-11-29T23%3A00%3A00Z&to=2027-01-03T22%3A59%3A59Z&limit=1000";
  const { c, objectAddress } = await setup((req) => {
    if (req.path === due) return { body: [{ id: "a", displayName: "Report", types: ["tasks:Task", "tasks:Deadline"], value: "2026-12-07T09:00:00Z" }] };
    if (req.method === "POST" && req.path === "/v1/objects/batch") return { body: { objects: [{ id: "a", parts: [
      { type: "tasks:Task", attributes: { subject: "Report", status: "open" } }, { type: "tasks:Deadline", attributes: { direction: "against_us" } }] }] } };
    if (req.method === "GET" && req.path.startsWith("/v1/types/")) return { body: [] };
    return undefined;
  });
  const all = walk(c);
  const days = all.filter((e) => e.getAttribute?.("data-day"));
  assert.equal(days.length, 35);
  const links = all.filter((e) => e.localName === "a");
  assert.equal(links.length, 1);
  assert.equal(links[0].getAttribute("href"), objectAddress("a"));
  assert.match(links[0].getAttribute("class"), /tasks-cal-deadline/);
  assert.match(links[0].getAttribute("class"), /tasks-cal-against_us/);
  const cell = days.find((d) => d.getAttribute("data-day") === "2026-12-07");
  assert.ok(walk(cell).includes(links[0]));
});

test("an error answer is shown with its hint", { skip }, async () => {
  const { c } = await setup(() => ({ status: 403, body: { error_id: "auth.forbidden", description: "not allowed", hint: "ask for tasks:reader" } }));
  assert.match(c.textContent, /not allowed/);
  assert.match(c.textContent, /ask for tasks:reader/);
});

test("the address of an object opens it in the view _id", { skip }, async () => {
  const { objectAddress } = await setup(() => ({ body: [] }));
  assert.equal(objectAddress("1b2c"), "#a=_id&n=o%3A1b2c");
});

test("a new context (a selection in the view tree of the page) reads nothing again", { skip }, async () => {
  let reads = 0;
  const { c } = await setup((req) => { if (req.method === "GET") reads++; return { body: [] }; });
  const before = reads;
  assert.ok(before > 0, "the first drawing read the range");
  c.context = { id: "x", aspect: "tasks:mine", type: "tasks:Task", node: "o:x", attrs: {} };
  for (let i = 0; i < 5; i++) await settle();
  assert.equal(reads, before);
  c.lang = "de";
  for (let i = 0; i < 5; i++) await settle();
  assert.ok(reads > before, "a new language draws anew");
});
