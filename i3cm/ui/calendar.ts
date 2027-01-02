import { I3cmElement, el } from "@i3cm/ui";
import { KINDS, byDay, dayKey, load, range, shift, type Entry, type Kind, type View } from "./calendar-model.ts";

/** Where a click on an entry goes: the object in the built-in view `_id`. */
export function objectAddress(id: string): string {
  return `#${new URLSearchParams({ a: "_id", n: `o:${id}` })}`;
}

/**
 * `<tasks-calendar>`: the dates of tasks and deadlines as a month or week calendar. Due dates
 * (deadlines marked by direction), advance reminders of deadlines, appointments, resubmissions
 * and follow-ups; tasks that are done only on request. The data is read through the frame's
 * `api`, so the calendar shows what the caller may read and nothing else. The attribute
 * `view="week"` starts with the week; the month is the default.
 */
export class CalendarElement extends I3cmElement {
  view: View = "month";
  anchor: Date = new Date();
  showDone = false;
  hiddenKinds: Set<Kind> = new Set();
  private seq = 0;
  private started = false;
  private drawnWith: unknown[] = [];

  /**
   * Draw when the frame gives the api, the language or the texts anew. A new `context` (a
   * selection in a view tree on the same page), theme or catalog leaves the calendar as it is.
   */
  override update(): void {
    if (!this.api) return;
    const inputs = [this.api, this.lang, this.t];
    if (this.started && inputs.every((v, i) => v === this.drawnWith[i])) return;
    this.drawnWith = inputs;
    if (!this.started) {
      this.started = true;
      this.view = this.getAttribute("view") === "week" ? "week" : "month";
    }
    void this.refresh();
  }

  /** Read the shown range again and draw it; a newer call wins over an older one still running. */
  async refresh(): Promise<void> {
    const mine = ++this.seq;
    const { from, to, days } = range(this.view, this.anchor);
    this.replaceChildren(this.toolbar(from, to), el("p", { class: "tasks-cal-status" }, this.t("tasks-calendar-loading")));
    try {
      const { entries, truncated } = await load(this.api, from, to, this.showDone);
      if (mine !== this.seq) return;
      const shown = entries.filter((e) => !this.hiddenKinds.has(e.kind));
      const note = truncated ? [el("p", { class: "tasks-cal-status" }, this.t("tasks-calendar-truncated"))] : [];
      this.replaceChildren(this.toolbar(from, to), this.legend(), ...note, this.grid(days, byDay(shown)));
    } catch (e) {
      if (mine !== this.seq) return;
      const err = e as { description?: string | null; hint?: string | null; message?: string };
      const hint = err.hint ? [el("p", { class: "tasks-cal-hint" }, err.hint)] : [];
      this.replaceChildren(this.toolbar(from, to), el("p", { class: "tasks-cal-error" }, err.description ?? err.message ?? String(e)), ...hint);
    }
  }

  private go(change: () => void): void {
    change();
    void this.refresh();
  }

  private toolbar(from: Date, to: Date): HTMLElement {
    const fmt = new Intl.DateTimeFormat(this.lang || undefined, this.view === "month" ? { month: "long", year: "numeric" } : { day: "numeric", month: "short", year: "numeric" });
    const lastDay = new Date(to.getFullYear(), to.getMonth(), to.getDate() - 1);
    const title = this.view === "month" ? fmt.format(this.anchor) : `${fmt.format(from)} – ${fmt.format(lastDay)}`;
    const button = (label: string, onclick: () => void, pressed = false) =>
      el("fluent-button", { size: "small", appearance: pressed ? "primary" : "secondary", onclick }, label);
    return el("div", { class: "tasks-cal-toolbar" },
      button("‹", () => this.go(() => (this.anchor = shift(this.view, this.anchor, -1)))),
      button(this.t("tasks-calendar-today"), () => this.go(() => (this.anchor = new Date()))),
      button("›", () => this.go(() => (this.anchor = shift(this.view, this.anchor, 1)))),
      el("strong", { class: "tasks-cal-title" }, title),
      button(this.t("tasks-calendar-month"), () => this.go(() => (this.view = "month")), this.view === "month"),
      button(this.t("tasks-calendar-week"), () => this.go(() => (this.view = "week")), this.view === "week"),
      el("label", { class: "tasks-cal-done" },
        el("input", { type: "checkbox", checked: this.showDone, onchange: (ev: Event) => this.go(() => (this.showDone = (ev.target as HTMLInputElement).checked)) }),
        this.t("tasks-calendar-show-done")));
  }

  private legend(): HTMLElement {
    return el("div", { class: "tasks-cal-legend" }, KINDS.map((k) =>
      el("label", { class: `tasks-cal-kind tasks-cal-${k}` },
        el("input", { type: "checkbox", checked: !this.hiddenKinds.has(k), onchange: (ev: Event) => this.go(() => {
          if ((ev.target as HTMLInputElement).checked) this.hiddenKinds.delete(k);
          else this.hiddenKinds.add(k);
        }) }),
        this.t(`tasks-calendar-kind-${k}`))));
  }

  private grid(days: string[], entries: Map<string, Entry[]>): HTMLElement {
    const weekday = new Intl.DateTimeFormat(this.lang || undefined, { weekday: "short" });
    const time = new Intl.DateTimeFormat(this.lang || undefined, { hour: "2-digit", minute: "2-digit" });
    const today = dayKey(new Date());
    const month = this.anchor.getMonth();
    const head = days.slice(0, 7).map((d) => el("div", { class: "tasks-cal-weekday" }, weekday.format(new Date(`${d}T12:00:00`))));
    const cells = days.map((d) => {
      const date = new Date(`${d}T00:00:00`);
      const cls = ["tasks-cal-day", d === today ? "tasks-cal-today" : "", this.view === "month" && date.getMonth() !== month ? "tasks-cal-other" : ""].filter(Boolean).join(" ");
      return el("div", { class: cls, "data-day": d },
        el("div", { class: "tasks-cal-date" }, String(date.getDate())),
        (entries.get(d) ?? []).map((e) => this.entry(e, time)));
    });
    return el("div", { class: `tasks-cal-grid tasks-cal-${this.view}` }, head, cells);
  }

  private entry(e: Entry, time: Intl.DateTimeFormat): HTMLElement {
    const at = new Date(e.at);
    const clock = !e.allDay && (at.getHours() || at.getMinutes()) ? `${time.format(at)} ` : "";
    const cls = ["tasks-cal-entry", `tasks-cal-${e.kind}`, e.direction ? `tasks-cal-${e.direction}` : "", e.status === "done" || e.status === "cancelled" ? "tasks-cal-is-done" : ""].filter(Boolean).join(" ");
    const label = `${this.t(`tasks-calendar-kind-${e.kind}`)}: ${e.title}`;
    return el("a", { class: cls, href: objectAddress(e.id), title: label, "data-id": e.id }, `${clock}${e.title}`);
  }
}
