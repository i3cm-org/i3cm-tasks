import type { ProfileDef, OperationDef, HookDef, ScheduleDef, CarrierDef, FilterDef } from "@i3cm/lib";

/** Mandatory module: delivered with the base and active in every tenant from its creation. */
export const module = { name: "tasks", requires: ["base"], mandatory: true };
export const rooms: string[] = ["tasks"];
export const profiles: ProfileDef[] = [
  { name: "reader", rights: [
    { sign: "+", art: ["read"], types: ["tasks:Task", "tasks:Deadline"], room: "root" } ] },
  { name: "worker", includes: ["tasks:reader"], selfService: "Workers assign tasks and name escalation targets; that is their job.", rights: [
    { sign: "+", art: ["write", "create", "delete"], types: ["tasks:Task", "tasks:Deadline"], room: "root" },
    { sign: "+", art: ["place", "remove"], types: ["tasks:Task", "tasks:Deadline"], room: "root" } ] },
  { name: "assignee", selfService: "Assignees may hand a task on to others; they cannot reach tasks they are not assigned to.", rights: [
    { sign: "+", art: ["read", "write"], types: ["tasks:Task", "tasks:Deadline"], room: "root", when: "assignees = %me" } ] },
  /** Escalation targets see the tasks that would be escalated to them. */
  { name: "escalation", rights: [
    { sign: "+", art: ["read"], types: ["tasks:Task", "tasks:Deadline"], room: "root", when: "escalateTo = %me" } ] },
  /** Only for the module's account: what the worker may, and reading carriers to escalate to them. */
  { name: "system", includes: ["tasks:worker"], selfService: "The module's account adds escalation targets to the assignees of overdue tasks.", rights: [
    { sign: "+", art: ["read"], types: ["base:Carrier"], room: "root" } ] },
];
/** The module's own account: escalates. */
export const carriers: CarrierDef[] = [ { name: "system", profiles: ["system"] } ];
/** Templates of series: tasks with a recurrence rule (occurrences carry none). */
export const filters: Record<string, FilterDef> = {
  seriesRoot: { type: "tasks:Task", where: "recurrence.exists()" },
};
/**
 * Code in ops/. `complete` marks a task done and sets doneAt; `onDone` does the same when a task is
 * set to done in any other way, and clears doneAt when a done task is set back. A template entering
 * `@seriesRoot` gets a generator in the identity of whoever set the rule (`onSeriesStart`), which
 * runs `advance` hourly: it creates the next occurrence once the current one is done (the owner of
 * the generator gets it at once on completing, unless the task carries a deadline). Leaving
 * `@seriesRoot` removes the generator (`onSeriesEnd`). `adoptSeries` lets someone take over a
 * series. `checkRule` refuses a rule the module cannot run. `escalate` marks overdue tasks and
 * deadlines against us whose reminder date has come and adds `escalateTo` to the assignees.
 */
export const operations: OperationDef[] = [
  { name: "complete" },
  { name: "onDone" },
  { name: "advance" },
  { name: "adoptSeries" },
  { name: "onSeriesStart" },
  { name: "onSeriesEnd" },
  { name: "checkRule" },
  { name: "escalate" },
];
/** `checkRule` runs once at the end of every order that creates or updates a task. */
export const hooks: HookDef[] = [
  { type: "tasks:Task", on: "update", phase: "after", op: "onDone" },
  { type: "tasks:Task", on: "create", phase: "commit", op: "checkRule" },
  { type: "tasks:Task", on: "update", phase: "commit", op: "checkRule" },
  { filter: "@seriesRoot", on: "enter", op: "onSeriesStart" },
  { filter: "@seriesRoot", on: "leave", op: "onSeriesEnd" },
];
/** Runs as the module's account (`carriers`). */
export const schedules: ScheduleDef[] = [ { op: "escalate", rrule: "FREQ=HOURLY" } ];
