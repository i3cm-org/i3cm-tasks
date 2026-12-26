import type { ProfileDef, OperationDef, HookDef, ScheduleDef, CarrierDef, FilterDef, PageDef } from "@i3cm/lib";

/** Mandatory module: delivered with the base and active in every tenant from its creation. */
export const module = { name: "tasks", requires: ["base"], mandatory: true, version: "0.8.0-alpha.8", minKernel: "0.13.0-beta.2",
  kernelFeatures: ["clone", "blockers", "weak-references"] };
/** The work page `main`: the task calendar (template without `data-name` in `ui/tasks.html`), one row
 *  of the sidebar with its icon. Without `requires`: listed for everyone who sees the module. */
export const pages: PageDef[] = [
  { name: "main", level: "work", title: "Task calendar", titleKey: "tasks-page-main", icon: "tasks.svg" },
];
/** `tasks`: the module's room for tasks. `tasks-trays`: reserved for the rooms the module will keep
 *  per assignee and escalation target; this version places nothing there. */
export const rooms: string[] = ["tasks", "tasks-trays"];
/** The module's colour: it starts at entry 1 of the colour set the modules share. */
export const color = { start: 1 };
/**
 * Profiles carry no conditions and no minus rights (the kernel refuses both). Rights at `root` cover
 * every room. Workers neither place nor remove tasks: rooms are not moved by hand. The marker
 * `tasks:Open` and the record `tasks:Escalation` are read and written (as part of writing the whole
 * object) by whoever works on tasks; only the module's account attaches them. `write` on the record
 * is there for `may(id, "write")`, which asks every type of the object; `onTaskStep` refuses an
 * update of the record by anyone but the module's account.
 *
 * `delete` of the workers and `freeze` of the module's account are given only at the module's own
 * rooms `tasks` and `tasks-trays`, never at `root`: deleting or freezing a whole object may be
 * decided by a right on one of its types at its room, so a right on the module's types at `root`
 * must not reach every object a task hangs on. `read`, `write` and `create` stay at `root`. A task
 * in another room is deleted (and its record detached to arm the escalation again) by someone with
 * a right at that room. The module's account keeps `create` and `delete` on the marker and the
 * record at `root`: it attaches and detaches them at tasks in any room (detaching a type needs
 * `delete` on it). A right on the module's types never deletes another module's object: the hook
 * `onTaskDelete` refuses that (`tasks.delete_reserved`).
 */
export const profiles: ProfileDef[] = [
  { name: "reader", rights: [
    { sign: "+", art: ["read"], types: ["tasks:Task", "tasks:Deadline", "tasks:Open", "tasks:Escalation"], room: "root" } ] },
  { name: "worker", includes: ["tasks:reader"], rights: [
    { sign: "+", art: ["write", "create"], types: ["tasks:Task", "tasks:Deadline"], room: "root" },
    { sign: "+", art: ["write"], types: ["tasks:Open", "tasks:Escalation"], room: "root" },
    { sign: "+", art: ["delete"], types: ["tasks:Task", "tasks:Deadline", "tasks:Open", "tasks:Escalation"], room: "tasks" },
    { sign: "+", art: ["delete"], types: ["tasks:Task", "tasks:Deadline", "tasks:Open", "tasks:Escalation"], room: "tasks-trays" } ] },
  /** Acts at tray rooms once the module keeps them; gives nothing before. */
  { name: "assignee", rights: [
    { sign: "+", art: ["read", "write"], types: ["tasks:Task", "tasks:Deadline", "tasks:Open", "tasks:Escalation"], room: "tasks-trays" } ] },
  /** Acts at tray rooms once the module keeps them; gives nothing before. */
  { name: "escalation", rights: [
    { sign: "+", art: ["read"], types: ["tasks:Task", "tasks:Deadline", "tasks:Open", "tasks:Escalation"], room: "tasks-trays" } ] },
  /** Only for the module's account: what the worker may, reading carriers to escalate to them,
   *  reading which module a carrier belongs to (`base:Registered`), so that only a module's carrier
   *  sets the role of its objects, attaching and detaching the marker `tasks:Open`, attaching the
   *  record `tasks:Escalation` when it escalates, and freezing closed trees of tasks (`freeze` on
   *  the types a closed task of the module's own carries; the kernel asks it on each explicit type
   *  of the object, and the right on the top task covers its subtasks; only in the module's rooms,
   *  see above). */
  { name: "system", includes: ["tasks:worker"], rights: [
    { sign: "+", art: ["read"], types: ["base:Carrier", "base:Registered"], room: "root" },
    { sign: "+", art: ["create", "delete"], types: ["tasks:Open", "tasks:Escalation"], room: "root" },
    { sign: "+", art: ["freeze"], types: ["tasks:Task", "tasks:Deadline", "tasks:Escalation"], room: "tasks" },
    { sign: "+", art: ["freeze"], types: ["tasks:Task", "tasks:Deadline", "tasks:Escalation"], room: "tasks-trays" } ] },
];
/** The module's own account: escalates and freezes closed trees of tasks. */
export const carriers: CarrierDef[] = [ { name: "system", profiles: ["system"] } ];
/** `seriesRoot`: templates of series, tasks with a recurrence rule (occurrences carry none). */
export const filters: Record<string, FilterDef> = {
  seriesRoot: { type: "tasks:Task", where: "recurrence.exists()" },
  /** Tasks that are not closed (neither done nor cancelled). */
  open: { type: "tasks:Task", where: "status != 'done' and status != 'cancelled'" },
  /** Candidates of `freezeClosed`: top tasks (no parent) without a role, closed at least 30 days
   *  ago (a task created closed counts from its creation), not frozen. A named filter, because a
   *  query may follow the reference end `parent` only through a named filter alone. */
  freezeCandidates: { type: "tasks:Task", where: "parent.empty() and role.empty() and (status = 'done' or status = 'cancelled') and (doneAt <= now() - 30 days or (doneAt.empty() and _createdAt <= now() - 30 days)) and _frozen = false" },
};
/**
 * Code in ops/. `complete` marks a task done. The object hook `onTaskStep` runs after every step of
 * a task (create, update, attaching or detaching any type of its object, linking it under a parent
 * or a subtask under it): it checks what depends on the step (who sets the role, who attaches or
 * detaches the task at another module's object, that a task with a role is not closed, no subtasks
 * at another module's object) and writes the step's consequences: `doneAt`, `waitingFor`, the
 * marker `tasks:Open`, and the next occurrence of a series when its current one is closed (the
 * owner of the generator gets it at once, unless the task carries a deadline). For a clone (the
 * kernel runs the create hooks with `clonedFrom` for the clone and each cloned subtask) it opens
 * the copy: a closed or started task is set back to `open`. The transaction hook
 * `checkTasks` checks the rules on the end state of each order, reading only. A template entering
 * `@seriesRoot` gets a generator in the identity of whoever set the rule (`onSeriesStart`), which
 * runs `advance` hourly: it creates the next occurrence once the current one is closed (done or
 * cancelled). Leaving `@seriesRoot` removes the generator (`onSeriesEnd`). `adoptSeries` lets
 * someone take over a series. `escalate` escalates overdue tasks and deadlines against us whose
 * reminder date has come, each in a transaction of its own: it attaches `tasks:Escalation` and adds
 * `escalateTo` to the assignees. Before that it turns tasks an earlier version escalated
 * (`escalatedAt`) into the new form, in sections of one transaction each. `freezeClosed` freezes
 * every whole tree of tasks closed for 30 days, each in a transaction of its own. `onTaskDelete`
 * refuses deleting another module's object on a task's rights alone, and dissolves a series whose
 * template is deleted: it unlinks `series` at the occurrences, with the deleter's rights.
 */
export const operations: OperationDef[] = [
  { name: "complete" }, { name: "advance" }, { name: "adoptSeries" },
  { name: "onTaskStep", hookOnly: true, impersonates: ["system"] }, { name: "checkTasks", hookOnly: true },
  { name: "onSeriesStart", hookOnly: true }, { name: "onSeriesEnd", hookOnly: true },
  /** The schedule's operation: it refuses any identity but the module's account. It impersonates
   *  the account only to tell whether it already runs as it. */
  { name: "escalate", impersonates: ["system"] },
  /** The hourly schedule's operation: like `escalate`, it refuses any identity but the module's
   *  account and impersonates it only to tell whether it already runs as it. */
  { name: "freezeClosed", impersonates: ["system"] },
  /** Before a delete it reads the object and the deleter's account also as the module's account
   *  (whose types the object carries, whose carrier deletes); after a template is deleted it asks
   *  the kernel's `blockers` as the module's account to find the occurrences. It writes only in
   *  the deleter's identity. */
  { name: "onTaskDelete", hookOnly: true, impersonates: ["system"] },
  { name: "unlinkRoleSeries", hookOnly: true },
  { name: "markOpenTasks", hookOnly: true },
  { name: "migrateEscalations", hookOnly: true },
];
/** `onTaskStep` runs after each step: `create` (also attaching `tasks:Task` and cloning a task, for
 *  which the kernel runs the create hooks), `update`, `attach` and `detach` of any type of a task's object (so also
 *  detaching `tasks:Task`, and the marker it writes itself, which finds nothing left to do), and
 *  links at `parent` and `subtasks`. `checkTasks` runs once at the end of every order that changes
 *  tasks, on the end state, as the module's account. */
export const hooks: HookDef[] = [
  { type: "tasks:Task", on: "create", phase: "after", op: "onTaskStep" },
  { type: "tasks:Task", on: "update", phase: "after", op: "onTaskStep" },
  { type: "tasks:Task", on: "attach", phase: "after", op: "onTaskStep" },
  { type: "tasks:Task", on: "detach", phase: "after", op: "onTaskStep" },
  { type: "tasks:Task", on: "link", end: "parent", phase: "after", op: "onTaskStep" },
  { type: "tasks:Task", on: "link", end: "subtasks", phase: "after", op: "onTaskStep" },
  /** Before an update and a detach, on the state before them: a role of another module is changed
   *  or cleared, and its task detached, only by that module's carrier, whatever types of the object
   *  the writer may read; `escalatedAt` is set only to the value it has. */
  { type: "tasks:Task", on: "update", phase: "before", op: "onTaskStep" },
  { type: "tasks:Task", on: "detach", phase: "before", op: "onTaskStep" },
  { type: "tasks:Task", phase: "transaction", on: ["create", "update", "attach", "detach", "link", "part"], op: "checkTasks" },
  /** Before deleting an object that carries a task: deleting an object that carries types of other
   *  modules needs the right to delete one of those (or that module's carrier), whatever the right
   *  to delete the whole; a task's rights alone never delete another module's object. After a
   *  task is deleted, in the identity of the order: deleting a template unlinks `series` at the
   *  occurrences the deleter may write, so the series dissolves. */
  { type: "tasks:Task", on: "delete", phase: "before", op: "onTaskDelete" },
  { type: "tasks:Task", on: "delete", phase: "after", op: "onTaskDelete" },
  { filter: "@seriesRoot", on: "enter", op: "onSeriesStart" },
  { filter: "@seriesRoot", on: "leave", op: "onSeriesEnd" },
  /** Lifecycle, as the carrier: removes series links of tasks with a role that versions before
   *  0.7.0-alpha.10 let someone write (in sections; an upgrade from 0.7.0-alpha.11 on ends at once),
   *  one transaction of its own per task, or in the section's order on a kernel that refuses such
   *  transactions in a lifecycle hook. */
  { on: "activate", op: "unlinkRoleSeries" },
  { on: "upgrade", op: "unlinkRoleSeries" },
  /** Lifecycle, as the carrier: attaches the marker tasks:Open to open tasks and tasks with a role
   *  of versions before 0.8.0-alpha.1 (in sections; an upgrade from 0.8.0-alpha.1 on ends at once). */
  { on: "activate", op: "markOpenTasks" },
  { on: "upgrade", op: "markOpenTasks" },
  /** Lifecycle, as the carrier, last: turns escalatedAt of earlier versions into tasks:Escalation in
   *  transactions of a few hundred tasks, within a time budget; what it leaves (also everything on a
   *  kernel that refuses the module's transactions in a lifecycle hook) the hourly escalate does. */
  { on: "activate", op: "migrateEscalations" },
  { on: "upgrade", op: "migrateEscalations" },
];
/** Run as the module's account (`carriers`); `escalate` also turns `escalatedAt` of earlier
 *  versions into `tasks:Escalation`; `freezeClosed` freezes trees of tasks closed for 30 days. */
export const schedules: ScheduleDef[] = [ { op: "escalate", rrule: "FREQ=HOURLY" }, { op: "freezeClosed", rrule: "FREQ=HOURLY" } ];
