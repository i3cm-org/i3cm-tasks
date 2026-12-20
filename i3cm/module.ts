import type { ProfileDef, OperationDef, HookDef, ScheduleDef, CarrierDef, FilterDef } from "@i3cm/lib";

/** Mandatory module: delivered with the base and active in every tenant from its creation. */
export const module = { name: "tasks", requires: ["base"], mandatory: true, version: "0.7.0-alpha.12" };
/** `tasks`: the module's room for tasks. `tasks-trays`: reserved for the rooms the module will keep
 *  per assignee and escalation target; this version places nothing there. */
export const rooms: string[] = ["tasks", "tasks-trays"];
/** The module's colour: it starts at entry 1 of the colour set the modules share. */
export const color = { start: 1 };
/**
 * Profiles carry no conditions and no minus rights (the kernel refuses both). Rights at `root` cover
 * every room. Workers neither place nor remove tasks: rooms are not moved by hand.
 */
export const profiles: ProfileDef[] = [
  { name: "reader", rights: [
    { sign: "+", art: ["read"], types: ["tasks:Task", "tasks:Deadline"], room: "root" } ] },
  { name: "worker", includes: ["tasks:reader"], rights: [
    { sign: "+", art: ["write", "create", "delete"], types: ["tasks:Task", "tasks:Deadline"], room: "root" } ] },
  /** Acts at tray rooms once the module keeps them; gives nothing before. */
  { name: "assignee", rights: [
    { sign: "+", art: ["read", "write"], types: ["tasks:Task", "tasks:Deadline"], room: "tasks-trays" } ] },
  /** Acts at tray rooms once the module keeps them; gives nothing before. */
  { name: "escalation", rights: [
    { sign: "+", art: ["read"], types: ["tasks:Task", "tasks:Deadline"], room: "tasks-trays" } ] },
  /** Only for the module's account: what the worker may, reading carriers to escalate to them, and
   *  reading which module a carrier belongs to (`base:Registered`), so that only a module's carrier
   *  sets the role of its objects. */
  { name: "system", includes: ["tasks:worker"], rights: [
    { sign: "+", art: ["read"], types: ["base:Carrier", "base:Registered"], room: "root" } ] },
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
 * Code in ops/. `complete` marks a task done and sets doneAt; `onDone` sets doneAt when a task is
 * closed (done or cancelled) in any other way, and clears it when a closed task is opened again;
 * it clears waitingFor once a task waits no more. A template entering
 * `@seriesRoot` gets a generator in the identity of whoever set the rule (`onSeriesStart`), which
 * runs `advance` hourly: it creates the next occurrence once the current one is closed (done or cancelled) (the owner of
 * the generator gets it at once on completing, unless the task carries a deadline). Leaving
 * `@seriesRoot` removes the generator (`onSeriesEnd`). `adoptSeries` lets someone take over a
 * series. `checkRule` refuses a rule the module cannot run, a task with both `due` and `dueDate`, checks the responsible role, and lets only the carrier of a module whose type the object carries attach or detach the task there. `escalate` marks overdue tasks and
 * deadlines against us whose reminder date has come and adds `escalateTo` to the assignees.
 */
export const operations: OperationDef[] = [
  { name: "complete" }, { name: "advance" }, { name: "adoptSeries" },
  { name: "onDone", hookOnly: true },
  { name: "onSeriesStart" }, { name: "onSeriesEnd" }, { name: "checkRule", hookOnly: true, impersonates: ["system"] }, { name: "escalate" },
  { name: "unlinkRoleSeries", hookOnly: true },
];
/** `checkRule` runs once at the end of every order that creates, updates or attaches a task, or
 *  links a task under a parent or into a series (at commit for both ends, `parent` and `subtasks`,
 *  `series` and `occurrences`, `current` and `currentOf`), on the end
 *  state. It also runs after each create, update and link at `parent` for the checks that depend
 *  on what was written (kernels before 0.12.9 give commit hooks no operation). */
export const hooks: HookDef[] = [
  { type: "tasks:Task", on: "update", phase: "after", op: "onDone" },
  { type: "tasks:Task", on: "create", phase: "after", op: "checkRule" },
  { type: "tasks:Task", on: "update", phase: "after", op: "checkRule" },
  { type: "tasks:Task", on: "link", end: "parent", phase: "after", op: "checkRule" },
  /** Detaching runs the delete hooks: only the owner module takes the task off its object. */
  { type: "tasks:Task", on: "delete", phase: "before", op: "checkRule" },
  { type: "tasks:Task", on: "create", phase: "commit", op: "checkRule" },
  { type: "tasks:Task", on: "update", phase: "commit", op: "checkRule" },
  { type: "tasks:Task", on: "link", end: "parent", phase: "commit", op: "checkRule" },
  /** From the parent's end: catches a parent that carries a role. */
  { type: "tasks:Task", on: "link", end: "subtasks", phase: "commit", op: "checkRule" },
  /** Both ends of a series: a task with a role is neither an occurrence nor a template. */
  { type: "tasks:Task", on: "link", end: "series", phase: "commit", op: "checkRule" },
  { type: "tasks:Task", on: "link", end: "occurrences", phase: "commit", op: "checkRule" },
  { type: "tasks:Task", on: "link", end: "current", phase: "commit", op: "checkRule" },
  { type: "tasks:Task", on: "link", end: "currentOf", phase: "commit", op: "checkRule" },
  { filter: "@seriesRoot", on: "enter", op: "onSeriesStart" },
  { filter: "@seriesRoot", on: "leave", op: "onSeriesEnd" },
  /** Lifecycle, as the carrier: removes series links of tasks with a role that versions before
   *  0.7.0-alpha.10 let someone write (in sections; an upgrade from 0.7.0-alpha.10 on ends at once). */
  { on: "activate", op: "unlinkRoleSeries" },
  { on: "upgrade", op: "unlinkRoleSeries" },
];
/** Runs as the module's account (`carriers`). */
export const schedules: ScheduleDef[] = [ { op: "escalate", rrule: "FREQ=HOURLY" } ];
