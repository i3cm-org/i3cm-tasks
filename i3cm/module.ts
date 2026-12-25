import type { ProfileDef, OperationDef, HookDef, ScheduleDef, CarrierDef, FilterDef } from "@i3cm/lib";

/** Mandatory module: delivered with the base and active in every tenant from its creation. */
export const module = { name: "tasks", requires: ["base"], mandatory: true, version: "0.8.0-alpha.2", minKernel: "0.13.0-alpha.2" };
/** `tasks`: the module's room for tasks. `tasks-trays`: reserved for the rooms the module will keep
 *  per assignee and escalation target; this version places nothing there. */
export const rooms: string[] = ["tasks", "tasks-trays"];
/** The module's colour: it starts at entry 1 of the colour set the modules share. */
export const color = { start: 1 };
/**
 * Profiles carry no conditions and no minus rights (the kernel refuses both). Rights at `root` cover
 * every room. Workers neither place nor remove tasks: rooms are not moved by hand. The marker
 * `tasks:Open` and the record `tasks:Escalation` are read and written (as part of writing the whole
 * object) by whoever works on tasks, and deleted by whoever may delete tasks (the kernel asks
 * `delete` on every type of an object it deletes; detaching the escalation arms it again); only the
 * module's account attaches them. `write` on the record is there for `may(id, "write")`, which
 * asks every type of the object; `onTaskStep` refuses an update of the record by anyone but the
 * module's account.
 */
export const profiles: ProfileDef[] = [
  { name: "reader", rights: [
    { sign: "+", art: ["read"], types: ["tasks:Task", "tasks:Deadline", "tasks:Open", "tasks:Escalation"], room: "root" } ] },
  { name: "worker", includes: ["tasks:reader"], rights: [
    { sign: "+", art: ["write", "create", "delete"], types: ["tasks:Task", "tasks:Deadline"], room: "root" },
    { sign: "+", art: ["write", "delete"], types: ["tasks:Open", "tasks:Escalation"], room: "root" } ] },
  /** Acts at tray rooms once the module keeps them; gives nothing before. */
  { name: "assignee", rights: [
    { sign: "+", art: ["read", "write"], types: ["tasks:Task", "tasks:Deadline", "tasks:Open", "tasks:Escalation"], room: "tasks-trays" } ] },
  /** Acts at tray rooms once the module keeps them; gives nothing before. */
  { name: "escalation", rights: [
    { sign: "+", art: ["read"], types: ["tasks:Task", "tasks:Deadline", "tasks:Open", "tasks:Escalation"], room: "tasks-trays" } ] },
  /** Only for the module's account: what the worker may, reading carriers to escalate to them,
   *  reading which module a carrier belongs to (`base:Registered`), so that only a module's carrier
   *  sets the role of its objects, attaching and detaching the marker `tasks:Open`, and attaching the
   *  record `tasks:Escalation` when it escalates. */
  { name: "system", includes: ["tasks:worker"], rights: [
    { sign: "+", art: ["read"], types: ["base:Carrier", "base:Registered"], room: "root" },
    { sign: "+", art: ["create", "delete"], types: ["tasks:Open", "tasks:Escalation"], room: "root" } ] },
];
/** The module's own account: escalates. */
export const carriers: CarrierDef[] = [ { name: "system", profiles: ["system"] } ];
/** `seriesRoot`: templates of series, tasks with a recurrence rule (occurrences carry none). */
export const filters: Record<string, FilterDef> = {
  seriesRoot: { type: "tasks:Task", where: "recurrence.exists()" },
  /** Tasks that are not closed (neither done nor cancelled). */
  open: { type: "tasks:Task", where: "status != 'done' and status != 'cancelled'" },
};
/**
 * Code in ops/. `complete` marks a task done. The object hook `onTaskStep` runs after every step of
 * a task (create, update, attaching or detaching any type of its object, linking it under a parent
 * or a subtask under it): it checks what depends on the step (who sets the role, who attaches or
 * detaches the task at another module's object, that a task with a role is not closed, no subtasks
 * at another module's object) and writes the step's consequences: `doneAt`, `waitingFor`, the
 * marker `tasks:Open`, and the next occurrence of a series when its current one is closed (the
 * owner of the generator gets it at once, unless the task carries a deadline). The transaction hook
 * `checkTasks` checks the rules on the end state of each order, reading only. A template entering
 * `@seriesRoot` gets a generator in the identity of whoever set the rule (`onSeriesStart`), which
 * runs `advance` hourly: it creates the next occurrence once the current one is closed (done or
 * cancelled). Leaving `@seriesRoot` removes the generator (`onSeriesEnd`). `adoptSeries` lets
 * someone take over a series. `escalate` escalates overdue tasks and deadlines against us whose
 * reminder date has come, each in a transaction of its own: it attaches `tasks:Escalation` and adds
 * `escalateTo` to the assignees. Before that it turns tasks an earlier version escalated
 * (`escalatedAt`) into the new form, in sections of one transaction each.
 */
export const operations: OperationDef[] = [
  { name: "complete" }, { name: "advance" }, { name: "adoptSeries" },
  { name: "onTaskStep", hookOnly: true, impersonates: ["system"] }, { name: "checkTasks", hookOnly: true },
  { name: "onSeriesStart", hookOnly: true }, { name: "onSeriesEnd", hookOnly: true },
  /** The schedule's operation: it refuses any identity but the module's account. It impersonates
   *  the account only to tell whether it already runs as it. */
  { name: "escalate", impersonates: ["system"] },
  { name: "unlinkRoleSeries", hookOnly: true },
  { name: "markOpenTasks", hookOnly: true },
];
/** `onTaskStep` runs after each step: `create` (also attaching `tasks:Task`, for which the kernel
 *  runs the create hooks), `update`, `attach` and `detach` of any type of a task's object (so also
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
  { filter: "@seriesRoot", on: "enter", op: "onSeriesStart" },
  { filter: "@seriesRoot", on: "leave", op: "onSeriesEnd" },
  /** Lifecycle, as the carrier: removes series links of tasks with a role that versions before
   *  0.7.0-alpha.10 let someone write (in sections; an upgrade from 0.7.0-alpha.11 on ends at once).
   *  Both lifecycle hooks work in the kernel's sections, not in transactions of the module's own:
   *  while they run, the kernel refuses requests of such transactions that run the module's hooks. */
  { on: "activate", op: "unlinkRoleSeries" },
  { on: "upgrade", op: "unlinkRoleSeries" },
  /** Lifecycle, as the carrier: attaches the marker tasks:Open to open tasks and tasks with a role
   *  of versions before 0.8.0-alpha.1 (in sections; an upgrade from 0.8.0-alpha.1 on ends at once). */
  { on: "activate", op: "markOpenTasks" },
  { on: "upgrade", op: "markOpenTasks" },
];
/** Runs as the module's account (`carriers`); `escalate` also turns `escalatedAt` of earlier
 *  versions into `tasks:Escalation`. */
export const schedules: ScheduleDef[] = [ { op: "escalate", rrule: "FREQ=HOURLY" } ];
