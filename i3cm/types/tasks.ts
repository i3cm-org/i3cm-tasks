import { ns, requires, indexed, searchable, defaultView, iconWeight, partOf, ordered, noFreeze, noClone, movesWithHost, weak, Ref, Text, DateTime, LocalDate, Enum, Recurrence, AnyObject } from "@i3cm/lib";
import { Carrier, Person, Room } from "@i3cm/base";

/**
 * A task. To-dos and tasks are one type. Projects, checklists and series are structure, not
 * types of their own: a project is a task with subtasks, a checklist is an ordered list of
 * subtasks, a series is a task with a recurrence that later produces its occurrences.
 *
 * Dates: a task is due at a time (`due`) or on a day without a time (`dueDate`), never both. `deferredTo` puts a task aside until that time
 * (resubmission), `followUpAt` is when to follow up on a task that waits for someone else,
 * `plannedAt` is an appointment for doing it. "Overdue" is not a status; it is derived from
 * `due` and the current time, for a task with `dueDate` from the next day on in the tenant's time zone.
 *
 * A task ends `done` (completed) or `cancelled` (ended without a result). Both close it: it leaves
 * the views of open tasks and is not escalated. Closing a task (the operation `complete`, or
 * setting `status` to `done` or `cancelled` on an existing task) sets `doneAt`; the next
 * occurrence of a series follows in both cases (see `recurrence`). A task created closed gets no
 * `doneAt`.
 *
 * A clone of a task (the kernel's `clone`) is new work: the module opens it (`status` `open`) and
 * it takes over neither `doneAt`, `advancedAt` and `escalatedAt`, nor the links of a series, nor
 * an escalation, nor a deadline (`tasks:Deadline`). Its subtasks are cloned with it and opened too. A task attached to another
 * module's object is left out when that object is cloned (`@noClone` on the type).
 *
 * Search and mixed lists: the default view makes tasks count in the kernel's search; the subject
 * (also the display name), the description and whom the task waits for go into the full-text
 * index. The icon follows the status. The weight 0, the lowest, puts a task's entry after the
 * entries of the object it is attached to whenever that type names a weight above 0; at equal
 * weights the type names decide. A closed task offers no view unless it is a top-level task with
 * subtasks (`projects` shows those in any status); otherwise it opens by its link.
 */
@ns("tasks")
@defaultView({
  icon: "task.svg",
  iconRule: { attr: "status", map: { done: "task-done.svg", cancelled: "task-cancelled.svg", waiting: "task-waiting.svg" } },
  views: ["tasks:mine", "tasks:open", "tasks:projects", "tasks:roles"],
})
@iconWeight(0)
@noClone
export class Task {
  @indexed @searchable("A") subject!: string;
  @searchable("C") description?: Text<"MD" | "HTML">;
  @indexed status!: Enum<"open" | "in_progress" | "waiting" | "done" | "cancelled">;
  @indexed due?: DateTime;
  /**
   * The day the task is due, for a task due on a day without a time. A task carries either `due`
   * or `dueDate`; an order that writes one of them leaving both set is refused.
   */
  @indexed dueDate?: LocalDate;
  @indexed deferredTo?: DateTime;
  @indexed followUpAt?: DateTime;
  @indexed plannedAt?: DateTime;
  /** Set when the task is closed (`done` or `cancelled`), cleared when it is opened again. Not
   *  taken over by a clone, which starts open. */
  @noClone doneAt?: DateTime;
  /** Whom or what the task waits for while its status is `waiting`. */
  @searchable("D") waitingFor?: string;
  /** Where the task came from, e.g. a mail, a meeting or a module. */
  origin?: string;
  /**
   * The responsible role, when a module attaches the task to an object of its process: the name
   * of one of that module's profiles (`<ns>:<name>`, e.g. `mail:processOwner`). Whoever holds the
   * profile is responsible; the profile, not the task, gives them their rights; whether the profile
   * exists is not checked. A task with a role is neither a series nor part of a tree of subtasks.
   */
  @indexed role?: string;
  /**
   * Rule for a series (RFC 5545), only on its template: the task the occurrences point to with
   * `series`. The next occurrence is created once the current one is done. Only the rules the
   * module can run are accepted (see the README).
   */
  recurrence?: Recurrence;
  /**
   * Who is responsible. `@weak`, like `editor`, `concerns` and `escalateTo`: a task never keeps an
   * account, a group, a person or an object from being deleted. The delete ends the link (in a list
   * only the one to the deleted target) and gives the task a new version; a frozen task keeps it.
   */
  @weak assignees!: Ref<Carrier, "assignedTasks">[];
  @weak editor?: Ref<Person, "taskEdits">;
  @partOf @ordered parent?: Ref<Task, "subtasks">;
  /** On an occurrence: the template of its series. A clone of an occurrence is a single task. */
  @noClone series?: Ref<Task, "occurrences">;
  /** On a template: its latest occurrence (empty while the template is the only one). A clone of a
   *  template starts a series of its own. */
  @noClone current?: Ref<Task, "currentOf">;
  /** When the next occurrence was created after this one, or the series ended with it. */
  @indexed @noClone advancedAt?: DateTime;
  /** Objects the task is about. `@weak`: deleting such an object ends the link. */
  @weak concerns!: Ref<AnyObject, "relatedTasks">[];
  /**
   * When an earlier version escalated the task. This version records an escalation as
   * `tasks:Escalation` and writes this attribute no more: the schedule turns the value of a task
   * into the facet and clears it; a frozen task keeps it for good. Either form counts as escalated.
   */
  @indexed @noClone escalatedAt?: DateTime;
  /** Who is added to the assignees when the task is escalated. `@weak`, as `assignees`. */
  @weak escalateTo!: Ref<Carrier, "escalationTasks">[];
}

/**
 * A weighted deadline: a facet that a task carries in addition to `tasks:Task`. The date is the
 * task's `due`; the deadline adds whether it runs against us or for us, a reminder date ahead
 * of it and what happens when it passes.
 *
 * A clone does not take it over (`@noClone`), neither the clone of a task nor that of an object a
 * task hangs at: a weighted deadline belongs to one matter and must not stand twice in the
 * deadline book. Set it again on the copy where the copy has a deadline of its own. Every facet
 * that requires `tasks:Task` carries the mark, since a clone that leaves the task out must leave
 * its facets out too.
 */
@ns("tasks") @requires(Task) @noClone
export class Deadline {
  @indexed direction!: Enum<"against_us" | "for_us">;
  /** Advance reminder date (pre-deadline). */
  @indexed reminderAt?: DateTime;
  /** What happens when the deadline passes, e.g. loss of a right. */
  effect?: Text<"MD">;
  /** Legal or contractual basis of the deadline. */
  basis?: string;
}

/**
 * Marks a task as work still to do: the module attaches it while the task is open (`open`,
 * `in_progress`, `waiting`) or carries a `role`, and detaches it when the task is closed or
 * `tasks:Task` is detached. While it hangs at an object, or at one of its parts, the kernel does not
 * freeze the object (409 `object.no_freeze`); a closed task of one's own carries no marker and can be
 * frozen. Written only by the module's account; it moves with the task. A clone does not take it
 * over: the module attaches it to the clone, which is open.
 */
@ns("tasks") @requires(Task) @noFreeze @movesWithHost @noClone
export class Open {}

/**
 * The escalation of a task: when the module escalated it, to whom and why. The module's account
 * attaches it when it escalates the task and adds the targets to the assignees; detaching it arms
 * the escalation again, and it goes with `tasks:Task`. `escalationTargets` names the escalation targets by
 * their IDs as text, not as references, so a record of an escalation never holds a person or a
 * group back from being deleted. A clone does not take it over: the copy is not escalated.
 */
@ns("tasks") @requires(Task) @movesWithHost @noClone
export class Escalation {
  /** When the task was escalated. */
  @indexed escalationAt!: DateTime;
  /** The IDs of the targets (`escalateTo`) at that time. */
  escalationTargets?: string[];
  /** `overdue`: the task was past its due date; `reminder`: the reminder date of a deadline came. */
  escalationReason!: Enum<"overdue" | "reminder">;
}

/**
 * The trays of a rights holder (an account or a group): two rooms of the module's room kinds below
 * `tasks-trays`. The kernel's placement rules put tasks assigned to the holder into `taskRoom` (kind
 * `tasks:tray`, a room and a folder at once) and tasks that may be escalated to it into
 * `watchRoom` (kind `tasks:watch`). The holder sits on the seat `holder` of both rooms. Written
 * only by the module's account, always with both rooms in the same order; never taken over by a
 * clone.
 */
@ns("tasks") @requires(Carrier) @noClone
export class Tray {
  /** When the module set the trays up. */
  @indexed traySince!: DateTime;
  taskRoom!: Ref<Room, "taskRoomOf", "0..1">;
  watchRoom!: Ref<Room, "watchRoomOf", "0..1">;
}

/**
 * An absence of the holder of a tray: whole days from `from` to `until` (both included), in the
 * tenant's time zone. It lies in the task tray of a person account (the module refuses it anywhere
 * else) and belongs to that person; it names no person of its own. While it runs, the account in
 * `deputy` sits on the seat `deputy` of that tray and reads the tasks in it; the module seats and
 * unseats it, hourly and right after an absence is written. `deputy` is the ID of an account as
 * text, not a reference: an absence never holds an account back from being deleted. Never frozen;
 * the module deletes an absence 30 days after `until`.
 */
@ns("tasks") @noFreeze @noClone
export class Absence {
  /** The first day of the absence. */
  @indexed from!: LocalDate;
  /** The last day of the absence, included. */
  @indexed until!: LocalDate;
  /** The ID of the account that stands in while the absence runs. */
  deputy?: string;
}
