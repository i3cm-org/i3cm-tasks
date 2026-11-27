import type { ProfileDef, OperationDef, HookDef, ScheduleDef, CarrierDef } from "@i3cm/lib";

/** Mandatory module: delivered with the base and active in every tenant from its creation. */
export const module = { name: "tasks", requires: ["base"], mandatory: true };
export const rooms: string[] = ["tasks"];
export const profiles: ProfileDef[] = [
  { name: "reader", rights: [
    { sign: "+", art: ["read"], types: ["tasks:Task", "tasks:Deadline"], room: "root" } ] },
  { name: "worker", includes: ["tasks:reader"], rights: [
    { sign: "+", art: ["write", "create", "delete"], types: ["tasks:Task", "tasks:Deadline"], room: "root" },
    { sign: "+", art: ["place", "remove"], types: ["tasks:Task", "tasks:Deadline"], room: "root" },
    /** Assigning (assignees, escalateTo) changes who may access a task. */
    { sign: "+", art: ["grant"], types: ["tasks:Task", "tasks:Deadline"], room: "root" } ] },
  { name: "assignee", rights: [
    { sign: "+", art: ["read", "write"], types: ["tasks:Task", "tasks:Deadline"], room: "root", when: "assignees = %me" } ] },
  /** Escalation targets see the tasks that would be escalated to them. */
  { name: "escalation", rights: [
    { sign: "+", art: ["read"], types: ["tasks:Task", "tasks:Deadline"], room: "root", when: "escalateTo = %me" } ] },
  /** Only for the module's account: what the worker may, assigning, and reading carriers to link them. */
  { name: "system", includes: ["tasks:worker"], rights: [
    { sign: "+", art: ["grant"], types: ["tasks:Task", "tasks:Deadline"], room: "root" },
    { sign: "+", art: ["read"], types: ["base:Carrier"], room: "root" } ] },
];
/** The module's own account: writes next occurrences of series and escalates. */
export const carriers: CarrierDef[] = [ { name: "system", profiles: ["system"] } ];
/**
 * Code in ops/. `complete` marks a task done, sets doneAt and creates the next occurrence of a
 * series; `onDone` does the same when a task is set to done in any other way; `escalate` marks
 * overdue tasks and deadlines whose reminder date has come and adds `escalateTo` to the assignees.
 */
export const operations: OperationDef[] = [
  { name: "complete", impersonates: ["system"] },
  { name: "onDone", impersonates: ["system"] },
  { name: "escalate" },
];
export const hooks: HookDef[] = [ { type: "tasks:Task", on: "update", phase: "after", op: "onDone" } ];
export const schedules: ScheduleDef[] = [ { op: "escalate", rrule: "FREQ=HOURLY" } ];
