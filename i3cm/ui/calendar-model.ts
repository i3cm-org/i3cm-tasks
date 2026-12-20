// The data behind the calendar page, without DOM: date ranges of a month or week view and the
// entries in them. Everything comes from the public API with the caller's token, so the calendar
// shows exactly what the caller may read, as the views do.

/** The caller's authenticated fetch (the frame's `api`): resolves with the response, rejects on errors. */
export type Fetch = (path: string, init?: RequestInit) => Promise<{ json(): Promise<unknown> }>;

export type View = "month" | "week";

/** What a date of a task means. A due date of a task with a deadline facet is a deadline. */
export type Kind = "due" | "deadline" | "reminder" | "planned" | "resubmission" | "followUp";

export const KINDS: Kind[] = ["deadline", "reminder", "due", "planned", "resubmission", "followUp"];

/** One date of one task in the calendar. */
export interface Entry {
  id: string;
  kind: Kind;
  /** The date as the server gave it (RFC 3339, or `YYYY-MM-DD` for a day). */
  at: string;
  /** The local day of `at`, `YYYY-MM-DD`; for a task due on a day, `at` itself (`dueDate`). */
  day: string;
  /** A due date or deadline on a day without a time (`dueDate`): shown without a clock time. */
  allDay: boolean;
  title: string;
  status: string | null;
  /** For deadlines and reminders: `against_us` or `for_us`. */
  direction: string | null;
}

/** The dates the calendar reads: per type and attribute (all indexed) one list request, continued
 *  page by page. Due dates and deadlines come from the same sources; `day` marks an attribute that
 *  holds a day (`YYYY-MM-DD`), read by the local days of the range. */
export const SOURCES: { type: string; attr: string; kind: Kind; day?: boolean }[] = [
  { type: "tasks:Task", attr: "due", kind: "due" },
  { type: "tasks:Task", attr: "dueDate", kind: "due", day: true },
  { type: "tasks:Deadline", attr: "reminderAt", kind: "reminder" },
  { type: "tasks:Task", attr: "plannedAt", kind: "planned" },
  { type: "tasks:Task", attr: "deferredTo", kind: "resubmission" },
  { type: "tasks:Task", attr: "followUpAt", kind: "followUp" },
];

/** Rows per list request (the server's maximum) and requests per source before the view says it is incomplete. */
export const PAGE = 1000;
export const MAX_PAGES = 5;
/** Ids per batch read (the server's maximum). */
export const BATCH = 200;

const pad = (n: number) => String(n).padStart(2, "0");

/** The local day of a date, `YYYY-MM-DD`. */
export function dayKey(d: Date): string {
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
}

/** Midnight (local) of the Monday of the week of `d`. */
export function startOfWeek(d: Date): Date {
  const s = new Date(d.getFullYear(), d.getMonth(), d.getDate());
  s.setDate(s.getDate() - ((s.getDay() + 6) % 7));
  return s;
}

/** The days a view shows around `anchor`: a month as whole weeks (Monday to Sunday), or one week.
 *  `to` is the midnight after the last day. */
export function range(view: View, anchor: Date): { from: Date; to: Date; days: string[] } {
  const from = view === "week" ? startOfWeek(anchor) : startOfWeek(new Date(anchor.getFullYear(), anchor.getMonth(), 1));
  let to: Date;
  if (view === "week") {
    to = new Date(from.getFullYear(), from.getMonth(), from.getDate() + 7);
  } else {
    const last = new Date(anchor.getFullYear(), anchor.getMonth() + 1, 0);
    const end = startOfWeek(last);
    to = new Date(end.getFullYear(), end.getMonth(), end.getDate() + 7);
  }
  const days: string[] = [];
  for (let d = new Date(from); d < to; d = new Date(d.getFullYear(), d.getMonth(), d.getDate() + 1)) days.push(dayKey(d));
  return { from, to, days };
}

/** The anchor one month or week earlier (`step` -1) or later (+1). */
export function shift(view: View, anchor: Date, step: number): Date {
  return view === "week"
    ? new Date(anchor.getFullYear(), anchor.getMonth(), anchor.getDate() + 7 * step)
    : new Date(anchor.getFullYear(), anchor.getMonth() + step, 1);
}

/** RFC 3339 without milliseconds, as the server's date filters take it. */
export function stamp(d: Date): string {
  return d.toISOString().replace(/\.\d{3}Z$/, "Z");
}

interface Summary { id: string; displayName?: string; types?: string[]; value?: unknown }
interface Part { type: string; attributes?: Record<string, unknown> }
interface ObjectView { id: string; parts?: Part[] }

const attrs = (o: ObjectView | undefined, type: string) => o?.parts?.find((p) => p.type === type)?.attributes ?? {};
const str = (v: unknown) => (typeof v === "string" ? v : null);

/** All entries between `from` and `to` (exclusive) that the caller may read, sorted by day, then
 *  those on a day without a time first, then by date, kind and title. Tasks that are closed (done or cancelled) are left out unless `done` is set,
 *  as in the views.
 *  `truncated` says that a source had more rows than the calendar reads (`PAGE` × `MAX_PAGES`). */
export async function load(api: Fetch, from: Date, to: Date, done = false): Promise<{ entries: Entry[]; truncated: boolean }> {
  const first = dayKey(from), lastDay = dayKey(new Date(to.getTime() - 1000));
  const start = stamp(from), last = stamp(new Date(to.getTime() - 1000));
  let truncated = false;
  const found: { s: Summary; kind: Kind; day: boolean }[] = [];
  for (const src of SOURCES) {
    let after: string | null = null;
    for (let page = 0; ; page++) {
      if (page === MAX_PAGES) { truncated = true; break; }
      const q = new URLSearchParams({ attr: src.attr, from: src.day ? first : start, to: src.day ? lastDay : last, limit: String(PAGE) });
      if (after) q.set("after", after);
      const rows = (await (await api(`/v1/types/${encodeURIComponent(src.type)}/objects?${q}`)).json()) as Summary[];
      for (const s of rows) found.push({ s, kind: src.kind, day: src.day === true });
      if (rows.length < PAGE) break;
      after = rows[rows.length - 1].id;
    }
  }
  // status, subject and direction of every task in one batch read per 200 ids
  const ids = [...new Set(found.map((f) => f.s.id))];
  const objects = new Map<string, ObjectView>();
  for (let i = 0; i < ids.length; i += BATCH) {
    const r = (await (await api("/v1/objects/batch", {
      method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ ids: ids.slice(i, i + BATCH) }),
    })).json()) as { objects?: ObjectView[] };
    for (const o of r.objects ?? []) objects.set(o.id, o);
  }
  const entries: Entry[] = [];
  for (const { s, kind, day } of found) {
    const at = str(s.value);
    if (!at) continue;
    const o = objects.get(s.id);
    // an object that could not be read in full (gone in between) is left out
    if (!o) continue;
    const task = attrs(o, "tasks:Task");
    const status = str(task.status);
    if ((status === "done" || status === "cancelled") && !done) continue;
    const hasDeadline = (s.types ?? []).includes("tasks:Deadline") || o.parts?.some((p) => p.type === "tasks:Deadline") === true;
    const k: Kind = kind === "due" && hasDeadline ? "deadline" : kind;
    entries.push({
      id: s.id, kind: k, at, day: day ? at : dayKey(new Date(at)), allDay: day,
      title: str(task.subject) ?? s.displayName ?? s.id,
      status,
      direction: k === "deadline" || k === "reminder" ? str(attrs(o, "tasks:Deadline").direction) : null,
    });
  }
  // a task written by 0.7.0-alpha.3 carries `dueDate` and a copy in `due`: its day stands, once
  const days = new Set(entries.filter((e) => e.allDay).map((e) => e.id));
  const shown = entries.filter((e) => e.day >= first && e.day <= lastDay && !(days.has(e.id) && !e.allDay && (e.kind === "due" || e.kind === "deadline")));
  shown.sort((a, b) => a.day.localeCompare(b.day) || Number(b.allDay) - Number(a.allDay) || a.at.localeCompare(b.at) || KINDS.indexOf(a.kind) - KINDS.indexOf(b.kind) || a.title.localeCompare(b.title));
  return { entries: shown, truncated };
}

/** Entries by local day. */
export function byDay(entries: Entry[]): Map<string, Entry[]> {
  const m = new Map<string, Entry[]>();
  for (const e of entries) {
    const list = m.get(e.day);
    if (list) list.push(e);
    else m.set(e.day, [e]);
  }
  return m;
}
