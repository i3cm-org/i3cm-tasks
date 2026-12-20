// Tests of the calendar's data (no browser):
//   TZ=Europe/Berlin node --experimental-strip-types --test test/ui/*.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { BATCH, MAX_PAGES, PAGE, SOURCES, byDay, dayKey, load, range, shift, stamp } from "../../i3cm/ui/calendar-model.ts";

/** Answers like the frame's api: routes by method and path without query; records every call. */
function fakeApi(handler) {
  const calls = [];
  const api = async (path, init = {}) => {
    const method = init.method ?? "GET";
    const url = new URL(path, "http://x");
    const body = init.body ? JSON.parse(init.body) : undefined;
    calls.push({ method, path: url.pathname, query: Object.fromEntries(url.searchParams), body });
    const out = await handler({ method, path: url.pathname, query: url.searchParams, body });
    return { json: async () => out };
  };
  api.calls = calls;
  return api;
}

const task = (id, attrs, deadline) => ({ id, parts: [{ type: "tasks:Task", attributes: attrs }, ...(deadline ? [{ type: "tasks:Deadline", attributes: deadline }] : [])] });

test("the local time zone of the tests is Berlin", () => {
  assert.equal(new Date("2026-12-01T00:00:00Z").getTimezoneOffset(), -60);
});

test("a month is shown as whole weeks from Monday to Sunday", () => {
  const r = range("month", new Date(2026, 11, 15));
  assert.equal(r.days[0], "2026-11-30");
  assert.equal(r.days.at(-1), "2027-01-03");
  assert.equal(r.days.length, 35);
  assert.equal(dayKey(r.to), "2027-01-04");
});

test("a month that starts on a Monday starts with its first day", () => {
  const r = range("month", new Date(2027, 1, 10));
  assert.equal(r.days[0], "2027-02-01");
  assert.equal(r.days.at(-1), "2027-02-28");
});

test("a week runs from Monday to Sunday, also across a change of daylight saving time", () => {
  const r = range("week", new Date(2026, 9, 28));
  assert.deepEqual(r.days, ["2026-10-26", "2026-10-27", "2026-10-28", "2026-10-29", "2026-10-30", "2026-10-31", "2026-11-01"]);
  const s = range("week", new Date(2026, 10, 1));
  assert.equal(s.days[0], "2026-10-26");
});

test("shifting goes by months or weeks", () => {
  assert.equal(dayKey(shift("month", new Date(2026, 0, 31), 1)), "2026-02-01");
  assert.equal(dayKey(shift("month", new Date(2026, 0, 5), -1)), "2025-12-01");
  assert.equal(dayKey(shift("week", new Date(2026, 11, 31), 1)), "2027-01-07");
});

test("one list request per date with the range in UTC; ids read once in a batch", async () => {
  const api = fakeApi(({ method, path, query, body }) => {
    if (method === "POST") return { objects: body.ids.map((id) => task(id, { subject: `S ${id}`, status: "open" })) };
    if (path === "/v1/types/tasks%3ATask/objects" || path === "/v1/types/tasks:Task/objects") {
      if (query.get("attr") === "due") return [{ id: "a", displayName: "A", types: ["tasks:Task"], value: "2026-12-07T09:00:00+00:00" }];
      if (query.get("attr") === "plannedAt") return [{ id: "a", displayName: "A", types: ["tasks:Task"], value: "2026-12-03T13:30:00+00:00" }];
    }
    return [];
  });
  const { from, to } = range("month", new Date(2026, 11, 1));
  const { entries, truncated } = await load(api, from, to);
  assert.equal(truncated, false);
  const lists = api.calls.filter((c) => c.method === "GET");
  assert.deepEqual(lists.map((c) => `${decodeURIComponent(c.path)}?${c.query.attr}`), SOURCES.map((s) => `/v1/types/${s.type}/objects?${s.attr}`));
  // one day beyond both ends of the local range, for tasks due on a day (noon UTC)
  assert.deepEqual(lists[0].query, { attr: "due", from: "2026-11-28T23:00:00Z", to: "2027-01-04T22:59:59Z", limit: String(PAGE) });
  const batches = api.calls.filter((c) => c.method === "POST");
  assert.deepEqual(batches, [{ method: "POST", path: "/v1/objects/batch", query: {}, body: { ids: ["a"] } }]);
  assert.deepEqual(entries.map((e) => [e.kind, e.day, e.title]), [["planned", "2026-12-03", "S a"], ["due", "2026-12-07", "S a"]]);
});

test("a due date with a deadline facet is a deadline; reminders carry the direction", async () => {
  const api = fakeApi(({ method, body, query }) => {
    if (method === "POST") return { objects: body.ids.map((id) => task(id, { subject: "Appeal", status: "open" }, { direction: id === "f" ? "for_us" : "against_us" })) };
    if (query.get("attr") === "due") return [{ id: "d", types: ["tasks:Task", "tasks:Deadline"], value: "2026-12-10T00:00:00Z" }, { id: "f", types: ["tasks:Task", "tasks:Deadline"], value: "2026-12-11T00:00:00Z" }];
    if (query.get("attr") === "reminderAt") return [{ id: "d", types: ["tasks:Task", "tasks:Deadline"], value: "2026-12-03T00:00:00Z" }];
    return [];
  });
  const { from, to } = range("month", new Date(2026, 11, 1));
  const { entries } = await load(api, from, to);
  assert.deepEqual(entries.map((e) => [e.kind, e.direction, e.day]), [
    ["reminder", "against_us", "2026-12-03"], ["deadline", "against_us", "2026-12-10"], ["deadline", "for_us", "2026-12-11"]]);
});

test("a date late in the evening UTC belongs to the next local day", async () => {
  const api = fakeApi(({ method, body, query }) => {
    if (method === "POST") return { objects: body.ids.map((id) => task(id, { subject: "Late", status: "open" })) };
    return query.get("attr") === "due" ? [{ id: "x", types: ["tasks:Task"], value: "2026-12-07T23:30:00Z" }] : [];
  });
  const { from, to } = range("week", new Date(2026, 11, 7));
  const { entries } = await load(api, from, to);
  assert.equal(entries[0].day, "2026-12-08");
});

test("done tasks are left out unless asked for; unreadable ones always", async () => {
  const api = fakeApi(({ method, body, query }) => {
    if (method === "POST") return { objects: body.ids.filter((id) => id !== "gone").map((id) => task(id, { subject: id, status: id === "done" ? "done" : "open" })), missing: ["gone"] };
    return query.get("attr") === "due" ? ["open", "done", "gone"].map((id) => ({ id, types: ["tasks:Task"], value: "2026-12-07T09:00:00Z" })) : [];
  });
  const { from, to } = range("month", new Date(2026, 11, 1));
  assert.deepEqual((await load(api, from, to)).entries.map((e) => e.id), ["open"]);
  assert.deepEqual((await load(api, from, to, true)).entries.map((e) => e.id).sort(), ["done", "open"]);
});

test("cancelled tasks are left out like done ones, unless asked for", async () => {
  const api = fakeApi(({ method, body, query }) => {
    if (method === "POST") return { objects: body.ids.map((id) => task(id, { subject: id, status: id })) };
    return query.get("attr") === "due" ? ["open", "cancelled"].map((id) => ({ id, types: ["tasks:Task"], value: "2026-12-07T09:00:00Z" })) : [];
  });
  const { from, to } = range("month", new Date(2026, 11, 1));
  assert.deepEqual((await load(api, from, to)).entries.map((e) => e.id), ["open"]);
  assert.deepEqual((await load(api, from, to, true)).entries.map((e) => e.id).sort(), ["cancelled", "open"]);
});

test("a task due on a day stands on that day, without a time; other dates of it keep theirs", async () => {
  const api = fakeApi(({ method, body, query }) => {
    if (method === "POST") return { objects: body.ids.map((id) => task(id, { subject: id, status: "open", dueDate: "2026-12-24" }, id === "d" ? { direction: "against_us" } : undefined)) };
    if (query.get("attr") === "due") return ["t", "d"].map((id) => ({ id, types: id === "d" ? ["tasks:Task", "tasks:Deadline"] : ["tasks:Task"], value: "2026-12-24T12:00:00Z" }));
    if (query.get("attr") === "plannedAt") return [{ id: "t", types: ["tasks:Task"], value: "2026-12-22T23:30:00Z" }];
    return [];
  });
  const { from, to } = range("month", new Date(2026, 11, 1));
  const { entries } = await load(api, from, to);
  assert.deepEqual(entries.map((e) => [e.id, e.kind, e.day, e.allDay]), [
    ["t", "planned", "2026-12-23", false],
    ["d", "deadline", "2026-12-24", true],
    ["t", "due", "2026-12-24", true],
  ]);
});

test("dates read beyond the range are kept only when their day is in it; a day before its timed entries", async () => {
  const api = fakeApi(({ method, body, query }) => {
    if (method === "POST") return { objects: body.ids.map((id) => task(id, { subject: id, status: "open", ...(id.startsWith("day") ? { dueDate: id.slice(4) } : {}) })) };
    if (query.get("attr") !== "due") return [];
    return [
      { id: "day-2026-11-29", types: ["tasks:Task"], value: "2026-11-29T12:00:00Z" },
      { id: "day-2027-01-04", types: ["tasks:Task"], value: "2027-01-04T12:00:00Z" },
      { id: "before", types: ["tasks:Task"], value: "2026-11-29T20:00:00Z" },
      { id: "early", types: ["tasks:Task"], value: "2026-12-07T06:00:00Z" },
      { id: "day-2026-12-07", types: ["tasks:Task"], value: "2026-12-07T12:00:00Z" },
    ];
  });
  const { from, to } = range("month", new Date(2026, 11, 1));
  const { entries } = await load(api, from, to);
  assert.deepEqual(entries.map((e) => e.id), ["day-2026-12-07", "early"]);
});

test("full pages are followed with after, at most MAX_PAGES, then the view says it is incomplete", async () => {
  let n = 0;
  const api = fakeApi(({ method, body, query }) => {
    if (method === "POST") return { objects: body.ids.map((id) => task(id, { subject: id, status: "open" })) };
    if (query.get("attr") !== "due") return [];
    return Array.from({ length: PAGE }, () => ({ id: `t${++n}`, types: ["tasks:Task"], value: "2026-12-07T09:00:00Z" }));
  });
  const { from, to } = range("month", new Date(2026, 11, 1));
  const { entries, truncated } = await load(api, from, to);
  assert.equal(truncated, true);
  const due = api.calls.filter((c) => c.method === "GET" && c.query.attr === "due");
  assert.equal(due.length, MAX_PAGES);
  assert.equal(due[0].query.after, undefined);
  assert.equal(due[1].query.after, `t${PAGE}`);
  assert.equal(entries.length, PAGE * MAX_PAGES);
  const batches = api.calls.filter((c) => c.method === "POST");
  assert.equal(batches.length, (PAGE * MAX_PAGES) / BATCH);
  assert.ok(batches.every((b) => b.body.ids.length <= BATCH));
});

test("entries are grouped by day", () => {
  const m = byDay([{ day: "2026-12-01", id: "a" }, { day: "2026-12-02", id: "b" }, { day: "2026-12-01", id: "c" }]);
  assert.deepEqual([...m.keys()], ["2026-12-01", "2026-12-02"]);
  assert.deepEqual(m.get("2026-12-01").map((e) => e.id), ["a", "c"]);
});

test("stamps have no milliseconds", () => {
  assert.equal(stamp(new Date("2026-12-01T10:20:30.456Z")), "2026-12-01T10:20:30Z");
});
