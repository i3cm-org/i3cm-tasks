import { aspect } from "@i3cm/lib";

const taskNode = {
  attributes: { subject: "subject", status: "status", due: "due", dueDate: "dueDate", deferredTo: "deferredTo",
    followUpAt: "followUpAt", plannedAt: "plannedAt", waitingFor: "waitingFor", escalatedAt: "escalatedAt", escalationAt: "escalationAt",
    escalationReason: "escalationReason", role: "role",
    subtaskCount: "subtasks.count()" },
  subNodes: { subtasks: { path: "subtasks", folder: true, dropType: "tasks:Task" } },
  tabs: {
    subtasks: { path: "subtasks", columns: { subject: "subject", status: "status", due: "due" } },
    assignees: { path: "assignees" },
    concerns: { path: "concerns" },
    escalateTo: { path: "escalateTo" },
  },
};

/** My tasks: open tasks assigned to me or one of my groups, by status. */
export const mine = aspect("mine", {
  entry: { type: "tasks:Task", groupBy: ["status"], where: "assignees = %me and status != 'done' and status != 'cancelled'" },
  nodes: { "tasks:Task": taskNode },
});

/** Due and overdue: open tasks with a due date or day, by due day (tasks due on a day stand under "—" until views can group by either). */
export const due = aspect("due", {
  entry: { type: "tasks:Task", groupBy: ["due.toString().substring(0, 10)"], where: "(due.exists() or dueDate.exists()) and status != 'done' and status != 'cancelled'" },
  nodes: { "tasks:Task": taskNode },
});

/** Upcoming: open tasks due within the next seven days. */
export const upcoming = aspect("upcoming", {
  entry: { type: "tasks:Task", groupBy: ["due.toString().substring(0, 10)"], where: "((dueDate >= today() and dueDate <= today() + 7 days) or (due >= now() and due < today() + 8 days)) and status != 'done' and status != 'cancelled'" },
  nodes: { "tasks:Task": taskNode },
});

/** Overdue: open tasks whose due date has passed (a task due on a day: from the next day on). */
export const overdue = aspect("overdue", {
  entry: { type: "tasks:Task", groupBy: ["due.toString().substring(0, 10)"], where: "(dueDate < today() or due < now()) and status != 'done' and status != 'cancelled'" },
  nodes: { "tasks:Task": taskNode },
});

const deadlineNode = {
  attributes: { subject: "subject", due: "due", dueDate: "dueDate", direction: "direction", reminderAt: "reminderAt",
    status: "status", basis: "basis", escalatedAt: "escalatedAt", escalationAt: "escalationAt", escalationReason: "escalationReason" },
  tabs: { assignees: { path: "assignees" }, concerns: { path: "concerns" }, escalateTo: { path: "escalateTo" } },
};

/** Deadline book: open weighted deadlines, by month of the task's due date. */
export const deadlines = aspect("deadlines", {
  entry: { type: "tasks:Deadline", groupBy: ["due.toString().substring(0, 7)"], where: "status != 'done' and status != 'cancelled'" },
  nodes: { "tasks:Deadline": deadlineNode },
});

/** Deadline reminders: open weighted deadlines whose advance reminder date has come. */
export const deadlineReminders = aspect("deadlineReminders", {
  entry: { type: "tasks:Deadline", groupBy: ["reminderAt.toString().substring(0, 10)"], where: "reminderAt <= now() and status != 'done' and status != 'cancelled'" },
  nodes: { "tasks:Deadline": deadlineNode },
});

/** Resubmissions: open tasks put aside until a date, by that day. */
export const resubmissions = aspect("resubmissions", {
  entry: { type: "tasks:Task", groupBy: ["deferredTo.toString().substring(0, 10)"], where: "deferredTo.exists() and status != 'done' and status != 'cancelled'" },
  nodes: { "tasks:Task": taskNode },
});

/** Follow-ups: waiting tasks with a follow-up date, by that day. */
export const followUps = aspect("followUps", {
  entry: { type: "tasks:Task", groupBy: ["followUpAt.toString().substring(0, 10)"], where: "followUpAt.exists() and status = 'waiting'" },
  nodes: { "tasks:Task": taskNode },
});

/** Open: every task that is neither done nor cancelled, by status. */
export const open = aspect("open", {
  entry: { type: "tasks:Task", groupBy: ["status"], where: "status != 'done' and status != 'cancelled'" },
  nodes: { "tasks:Task": taskNode },
});

/** By role: open tasks another module attached to an object of its process, by responsible role.
 *  Whoever holds the role reads them through the module's profile. */
export const roles = aspect("roles", {
  entry: { type: "tasks:Task", groupBy: ["role"], where: "role.exists() and status != 'done' and status != 'cancelled'" },
  nodes: { "tasks:Task": taskNode },
});

/** Projects: top-level tasks with subtasks, by status. */
export const projects = aspect("projects", {
  entry: { type: "tasks:Task", groupBy: ["status"], where: "parent.empty() and subtasks.exists()" },
  nodes: { "tasks:Task": taskNode },
});

/** Escalated: open tasks that were escalated, by due day. Both forms count: `tasks:Escalation`, and
 *  `escalatedAt` of an earlier version on a task not yet turned into the new form. */
export const escalated = aspect("escalated", {
  entry: { type: "tasks:Task", groupBy: ["due.toString().substring(0, 10)"], where: "(escalatedAt.exists() or escalationAt.exists()) and status != 'done' and status != 'cancelled'" },
  nodes: { "tasks:Task": taskNode },
});

/** Escalated to me: open tasks that name me or one of my groups as escalation target, by due day.
 *  Escalation targets see such tasks before and after the escalation. */
export const escalatedToMe = aspect("escalatedToMe", {
  entry: { type: "tasks:Task", groupBy: ["due.toString().substring(0, 10)"], where: "escalateTo = %me and status != 'done' and status != 'cancelled'" },
  nodes: { "tasks:Task": taskNode },
});
