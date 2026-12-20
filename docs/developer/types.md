# Types

Source: `i3cm/types/tasks.ts`; named filters in `i3cm/module.ts`. Notation as in the kernel's
[type notation](https://github.com/i3cm-org/i3cm-base/blob/main/docs/developer/types.md): `?`
marks an optional attribute, `Ref<T, "end">` names the opposite end at `T`, `[]` means 0..n.
Other modules import the types from `@i3cm/tasks` (`i3cm/index.ts`).

## `tasks:Task`

One type for to-dos and tasks. Projects, checklists and series are structure, not types of their
own:

- a **project** is a task with subtasks (`parent` / `subtasks`);
- a **checklist** is an ordered list of subtasks (`@ordered` on `parent`);
- a **series** is a task with a `recurrence` rule (its template) that produces occurrences.

"Overdue" is not a status; it is derived from `due` and the current time (views `overdue`, `due`;
escalation).

### Attributes

| Attribute | Type | Meaning |
|---|---|---|
| `subject` | `string`, `@indexed` | Subject; also the display name (`tasks-Task-name = { $subject }`) |
| `description?` | `Text<"MD" \| "HTML">` | Description |
| `status` | `Enum<"open" \| "in_progress" \| "waiting" \| "done">`, `@indexed` | Status. "Open" in views means any status but `done` |
| `due?` | `DateTime`, `@indexed` | Due date, on every task; for a task with a deadline facet it is the deadline |
| `deferredTo?` | `DateTime`, `@indexed` | Resubmission: the task is put aside until then |
| `followUpAt?` | `DateTime`, `@indexed` | When to follow up on a task that waits for someone else |
| `plannedAt?` | `DateTime`, `@indexed` | Appointment for doing the task |
| `doneAt?` | `DateTime` | Set when the task is completed, cleared when it is set back from `done`. A task created as `done` gets none |
| `waitingFor?` | `string` | Whom or what the task waits for while its status is `waiting` |
| `origin?` | `string` | Where the task came from (a mail, a meeting, a module) |
| `role?` | `string`, `@indexed` | Responsible role of a task another module attaches to an object of its process: a profile name `<ns>:<name>` of that module (since 0.7.0-alpha.1; see [Tasks from other modules](#tasks-from-other-modules)) |
| `recurrence?` | `Recurrence` | RFC 5545 rule of a series, only on its template; only the [supported subset](operations.md#supported-rules) is accepted |
| `advancedAt?` | `DateTime`, `@indexed` | On an occurrence: when the next occurrence was created after it, or the series ended with it. Guards against creating the next one twice |
| `escalatedAt?` | `DateTime`, `@indexed` | When the task was escalated; empty means not escalated. Emptying it arms escalation again |

`doneAt`, `advancedAt` and `escalatedAt` are written by the module's code; they are ordinary
attributes and can be written by anyone with write on the task.

### Reference ends

| End at `Task` | Target | Opposite end at target | Cardinality here | Meaning |
|---|---|---|---|---|
| `assignees` | `base:Carrier` | `assignedTasks` | 0..n | Who is responsible: persons, groups, agent accounts. Drives the view `mine` and the profile `tasks:assignee` |
| `editor` | `base:Person` | `taskEdits` | 0..1 | The person working on the task |
| `parent` | `tasks:Task` | `subtasks` | 0..1 | The task this one is a subtask of. `@partOf`: subtasks follow their parent (same room, deleted with it). `@ordered`: the order of `subtasks` is kept (checklists) |
| `series` | `tasks:Task` | `occurrences` | 0..1 | On an occurrence: the template of its series |
| `current` | `tasks:Task` | `currentOf` | 0..1 | On a template: its latest occurrence (empty while the template is the only one) |
| `concerns` | any object (`AnyObject`) | `relatedTasks` | 0..n | Objects the task is about (a document, a customer, a mail) |
| `escalateTo` | `base:Carrier` | `escalationTasks` | 0..n | Who is added to `assignees` when the task is escalated; drives `escalatedToMe` and the profile `tasks:escalation` |

`parent` does not carry `@inheritsRights`: rights on a project do not reach its subtasks.

### Series in the data

| Object | `recurrence` | `series` | `current` | `occurrences` |
|---|---|---|---|---|
| Template | the rule | empty | latest occurrence, or empty | all occurrences |
| Occurrence | empty (a rule set here starts nothing) | the template | empty | empty |

The template is itself the first task of the series; `COUNT` counts it.

## Tasks from other modules

A module whose process needs a person (a decision, a release, or work its drones gave up on) does
not create a task object of its own. It attaches `tasks:Task` to the object that is still
unfinished (an `attach` operation), and the object shows up wherever tasks are listed. There is one
state: the module's own attributes say what is open; the task says who should act.

- **What the module writes:** `subject`, the message, one line it keeps up to date (for example
  "Channel failing since 2026-12-18; 3 deliveries refused"); `status: "open"`; `role`, the name of
  one of its own profiles that stands for the responsible role of the process (for example
  `mail:processOwner`); optionally `description`, `due`, `assignees` and `escalateTo`.
- **Who is responsible:** whoever holds the profile named in `role`, and the `assignees`. The
  tenant decides who holds the profile. Attaching the task to an existing object without a role and
  without an assignee is refused (`tasks.no_responsible`).
- **Rights:** the task gives none. The module's profile for the role gives `read` and `write` on
  `tasks:Task` (and what it wants to show of its own types) in the rooms where its objects lie; the
  module's own account needs `create` and `write` on `tasks:Task` there to attach and update the
  task. A profile may name `tasks:Task` when the module lists `tasks` in `requires`. Writing the
  task part needs `write` on `tasks:Task` only, not on the module's type.
- **The end:** when nothing is open any more on its own attributes, the module takes the task off
  again (`detach`). It does not set `done` on an attached task; the history of the object keeps what
  happened.
- **Limits:** the role must name a profile of a module whose type the object carries
  (`tasks.role_invalid`); a task with a role has no `recurrence`, no `parent` and no subtasks
  (`tasks.role_not_allowed`). A frozen object cannot get a type: attach the task to the object in
  which the module keeps the state of its processing instead.

`role` is a plain string for now; whether the profile exists is not checked.

## `tasks:Tray` (planned)

Declared for the planned adaptation to kernel 0.12 (see
[decision 0010](../decisions/0010-assignee-access-through-trays.md)); no operation declared in
`module.ts` writes it yet. A facet (`@requires(base:Carrier)`) on an account or group: the two rooms
the module would keep for that rights holder.

| Attribute or end | Type | Meaning |
|---|---|---|
| `traySince` | `DateTime`, required, indexed | when the module set the trays up |
| `taskRoom` | `Ref<base:Room>`, required; reverse end `taskRoomOf` (0..1) | room for tasks assigned to the holder |
| `watchRoom` | `Ref<base:Room>`, required; reverse end `watchRoomOf` (0..1) | room for tasks that would be escalated to the holder |

## `tasks:Deadline`

A weighted deadline: a facet (`@requires(Task)`) attached to a task, not an object of its own.
The date is the task's `due`; the facet adds the direction, an advance reminder and what happens
when the deadline passes.

| Attribute | Type | Meaning |
|---|---|---|
| `direction` | `Enum<"against_us" \| "for_us">`, `@indexed` | Whether the deadline runs against us (we must act) or for us (the other side must) |
| `reminderAt?` | `DateTime`, `@indexed` | Advance reminder date (pre-deadline) |
| `effect?` | `Text<"MD">` | What happens when the deadline passes, e.g. loss of a right |
| `basis?` | `string` | Legal or contractual basis |

Attach it with an `attach` operation on an existing task, or create a task with both types in one
`create`. A deadline against us is escalated from its reminder date; a deadline for us is never
escalated ([operations](operations.md#escalate)).

## Enums

| Enum | Values (English display text) |
|---|---|
| `tasks:Task.status` | `open` (Open), `in_progress` (In progress), `waiting` (Waiting), `done` (Done) |
| `tasks:Deadline.direction` | `against_us` (Against us), `for_us` (For us) |

## Named filters

| Filter | Type | Condition | Used by |
|---|---|---|---|
| `@seriesRoot` (`@tasks:seriesRoot` in other modules) | `tasks:Task` | `recurrence.exists()` | The filter hooks `onSeriesStart` (enter) and `onSeriesEnd` (leave). Matches occurrences with a stray rule too; the code ignores those |

## Display texts

`i18n/en.ftl` and `de.ftl` hold `tasks-Task-name`, `tasks-Task-description`,
`tasks-Deadline-name`, `tasks-Deadline-description` and one text per enum value
(`tasks-Task-status-<value>`, `tasks-Deadline-direction-<value>`). Labels of views and the
calendar are described in [ui.md](ui.md#texts).
