# Operations, hooks and schedule

Declared in `i3cm/module.ts`; dispatched by name in `ops/component/src/lib.rs` to functions of
`ops/logic/src/lib.rs` (recurrence rules in `ops/logic/src/rrule.rs`). How the kernel runs module
code is in the kernel's
[module guide](https://github.com/i3cm-org/i3cm-base/blob/main/docs/developer/modules.md#module-code-webassembly).

| Operation | Run by | Function |
|---|---|---|
| `complete` | callers (REST, "Done" button) | `complete` |
| `adoptSeries` | callers | `adopt_series` |
| `advance` | the generator of each series, hourly | `advance` |
| `escalate` | the schedule, hourly, as `tasks:system` only (`impersonates: ["system"]`, to tell that identity) | `escalate` |
| `freezeClosed` | the schedule, hourly, as `tasks:system` only (`impersonates: ["system"]`, to tell that identity) | `freeze_closed` |
| `onTaskDelete` | object hook only (`hookOnly`, `impersonates: ["system"]`, to read the object and the deleter's account also as the module's account, and to ask the kernel's `blockers` as it after a template is deleted): `tasks:Task`, phases `before` and `after`, on `delete` | `on_task_delete` |
| `onTaskStep` | object hook only (`hookOnly`, `impersonates: ["system"]`): `tasks:Task`, phase `after`, on `create`, `update`, `attach`, `detach`, and `link` at the ends `parent` and `subtasks`; phase `before` on `update`, `detach` and `link` at `parent` and `subtasks` (only reads) | `on_task_step` |
| `checkTasks` | transaction hook only (`hookOnly`): `tasks:Task`, phase `transaction`, on `create`, `update`, `attach`, `detach`, `link` and `part` | `check_tasks` |
| `onSeriesStart` | filter hook only (`hookOnly`): `@seriesRoot`, `enter` | `on_series_start` |
| `onSeriesEnd` | filter hook only (`hookOnly`): `@seriesRoot`, `leave` | `on_series_end` |
| `unlinkRoleSeries` | lifecycle hook only (`hookOnly`): `activate` and `upgrade`, as `tasks:system` | `unlink_role_series` |
| `markOpenTasks` | lifecycle hook only (`hookOnly`): `activate` and `upgrade`, as `tasks:system` | `mark_open_tasks` |
| `migrateEscalations` | lifecycle hook only (`hookOnly`): `activate` and `upgrade`, as `tasks:system`, after the other two | `migrate_escalations_hook` |

Every operation runs as one order in the identity of whoever runs it (caller, order of the hook,
generator owner, or the carrier for the schedule and the lifecycle hooks). Calling an operation needs no right of its own;
each read and write inside is checked against that identity. Only `onTaskStep`, `onTaskDelete`,
`escalate` and `freezeClosed` are marked `impersonates` (for the carrier `tasks:system`):
`onTaskStep` writes the module's own derived values as the carrier, `onTaskDelete` only reads as
the carrier (whose types an object carries, whose carrier deletes) and writes in the deleter's
identity, `escalate` and `freezeClosed` only tell whether they run as the carrier;
`checkTasks` runs as that carrier anyway, as the kernel runs every transaction hook. None is a
data source (`dataSource`).

- `onTaskStep`, `checkTasks`, `onSeriesStart`, `onSeriesEnd`, `onTaskDelete`, `unlinkRoleSeries`,
  `markOpenTasks` and `migrateEscalations` are marked `hookOnly`: only their hooks run them. A request, a schedule or a call
  from module code is refused by the kernel with `module.hook_only` (400) before it runs, and
  `GET /v1/modules` leaves it out. To complete a task from outside, call `complete` or set
  `status` to `done`; to cancel it, set `status` to `cancelled`.
- `escalate` and `freezeClosed` are the schedules' operations; the kernel lets a schedule run no
  `hookOnly` operation, so they are not marked. Any identity but the module's account
  `tasks:system` is refused with `tasks.module_account_only` (422) before anything is read.

**Rights.** Whoever acts, acts with their own rights. Hook handlers are `hookOnly`. The module's
account writes only derived values of the module's own types (`doneAt`, `waitingFor`, the marker
`tasks:Open`, the record `tasks:Escalation`) and freezes only trees of the module's own tasks
(`freezeClosed`). Where a right is missing, the module does not make up
for it: the step is refused or the value is left as it is. Errors tell the caller only what it
reads itself; what the module's account reads besides serves the decision, not the answer.
- No operation moves a task under another parent or into another room. A subtask is hung under its
  parent in the order that creates it (a `link` of `parent`, which needs write on the parent).

Answers and errors are JSON. Errors of the module carry `error_id`, `status`, `description`,
`hint` and `params`; errors of the kernel (such as `version.changed`, `object.not_found`,
`rights.denied`) are passed on unchanged and abort the whole order.

## `complete`

`POST /v1/modules/tasks/ops/complete` with `{"id": "<task>"}`.

- **Parameters:** `id` only. A missing `id` or any other key fails with `tasks.bad_params`; the
  next occurrence takes its references from the task, not from parameters.
- **Rights:** read and write on the task.
- **Effect:** a task already `done` stays unchanged. Otherwise (also a `cancelled` one) one update sets `status: "done"`;
  `onTaskStep` adds `doneAt` (now, UTC, seconds) and runs the series step (below) within the same
  order. If the task belongs to a series whose rule cannot be parsed,
  `tasks.unsupported_rrule` is returned before anything is written.
- **Answer:** `{"id", "changed"}`; when `changed` is true, plus what the series step did:

| Answer keys | Meaning |
|---|---|
| `"next": null` | no series, or the task is not the current occurrence, or it was advanced already |
| `"next": "<id>", "due": "<date>"` | the next occurrence was created at once; for a task due on a day `"dueDate": "<day>"` instead of `due` |
| `"next": "<id>", …, "parentLeft": ["<task>"]` | as above, but created without the parent named: that parent is the task of another module's object (by a type of that module, also one the identity cannot see, or by its role), which takes no subtasks (an occurrence an earlier version hung there) |
| `"next": null, "pending": true` | the generator creates it at its next hourly run, or once the rights fit |
| `"next": null, "seriesEnded": true` | `COUNT` or `UNTIL` is used up; the generator was removed |
| `"next": null, "seriesEnded": true, "frozen": true` | the template or the parent of the occurrence is frozen; the generator was removed ([frozen series](#frozen-series)) |
| `"next": null, "pending": true, "reason": "parent_not_writable"` | the parent task may be read but not written; the generator stays active and creates the successor once the right is there |
| `"next": null, "seriesNeedsAdoption": true, "series": "<template>"` | the series has no generator; someone must adopt it |

**Series step** (run by `onTaskStep` when a task is closed): for the template of the task's series (its `series`, or
the task itself if it carries a rule), if the task is the current occurrence, is closed (`done` or
`cancelled`) and has no `advancedAt`, the next occurrence is created at once only when the identity owns the series
generator, may create a `tasks:Task` beside it (`may create@tasks:Task`), and the
task has no deadline facet. Whether a new object may carry `tasks:Deadline` cannot be asked before
it exists, and a failed write would abort the completion too, so such occurrences are left to the
generator.

## `onTaskStep` (object hook)

Runs after every step of a task, in the identity of the order: creating it, updating it, attaching
or detaching any type of its object (the kernel runs the create hooks of `tasks:Task` for an
attach, with `op.op` = `"attach"`, and the attach and detach hooks for every type of the object,
with `typeName`), and linking it under a parent or a subtask under it. Marked `hookOnly`: it cannot
be called directly. It does two things.

**Before an update and before detaching `tasks:Task`** (phase `before`, on the state before the
step, only reading):

- a step that changes `role` (to another value or `null`) of a task whose role is of another
  module is refused with `tasks.role_reserved` (422, `params`: `id`) unless the order runs as that
  module's carrier; a role written with the value it has passes, so clients may send whole parts
  back. This holds whatever types of the object the identity of the step may read;
- a step that sets `escalatedAt` to a value other than the one it has is refused with
  `tasks.escalated_at_reserved` (422) to anyone but the module's account; the value it has
  passes, also written as another RFC 3339 text of the same instant (`Z` for `+00:00`);
- detaching `tasks:Task` from a task whose role is of another module is refused with
  `tasks.part_reserved` (422, `params`: `id`, `modules`) unless the order runs as that module's
  carrier.

**Before a link at `parent` or `subtasks`** (phase `before`, on the state before the link, only
reading; since 0.9.0-alpha.1): a part goes with its whole when the whole is deleted, the kernel runs
no `delete` hook for it, and it lies in the whole's rooms, where the whole's rights reach it. So
hanging an existing task under a parent that the identity may delete, while it may not delete the
task itself (`may(id, "delete")` is false), is refused with `tasks.part_not_deletable` (422, `params`: `id` the task, `parent`).
Moving a subtask to a parent the identity may not delete either stays open to whoever may write
it, and so does hanging it under a parent when the identity may delete the task as well. Not
checked are new tasks: the links the kernel makes for a `create` with `sameWholeAs` and for a clone
(their `op` is the `create`), and an explicit link that names the subtask by the local name (`ref`)
of an object created earlier in the same order. A task created in the same order but linked by its
id is checked like an existing one.

The carrier is told by `base:Registered` on the order's account, read as the module's account:
when that fails (`as_carrier` refused, the account not readable), the writer counts as no
carrier and is not allowed.

**Whose object it is** is told by the object as the identity of the step reads it together with
what the module's account reads of it. Where neither sees another module's type, a type the
identity cannot see still counts: it may write every type it sees but not the whole object
(`may(id, "write")`). Then `role` is written only by a module's carrier, with a role of its own
module, and `tasks:Task` is attached or detached only by a module's carrier. A role of another
module on the task makes the object that module's as well: only its carrier changes the role,
and for subtasks and parents the object counts as another module's.

**It checks what depends on the step**, on the state right after it; a refusal aborts the whole
order:

- the step updates `tasks:Escalation` and does not run as the module's account `tasks:system`:
  `tasks.escalation_reserved` (422, `params`: `id`); detaching the record (to escalate the task
  again) stays open to whoever may. A create or attach that sets `escalatedAt` to a value (any
  account but the module's): `tasks.escalated_at_reserved` (422, `params`: `id`); an update is
  checked before it (above);
- a create or attach writes `role` (also `null`) on an object that carries a type of another
  module, and the order does not run as the carrier of that module, or sets a role of another
  module (an update is checked before it, above, with the same rule):
  `tasks.role_reserved` (422, `params`: `id`). Whoever holds the role works on the task (status,
  notes) but does not hand it on; the module does. The carrier is recognised by `base:Registered`
  on the order's account (`<module>:<name>`; a drone account of the module's form,
  `<module>:drone:<form>`, which the kernel gives from 0.13.0-beta.2 on to the accounts it makes
  for a module's drone forms, counts like the carrier; a login of that form without the
  registration does not), which `onTaskStep` reads as the carrier of
  `tasks` (a carrier does not see that part on its own account); an account that cannot be read
  counts as no carrier. An update that writes the value the role has changes nothing and passes. A
  tenant administrator cannot change the role either; the module's own operations do;
- the step writes a `role` that is not a profile name `<ns>:<name>` or one of a module whose type
  the object carries as the identity or the module's account sees it (for an update: a role it
  changes, checked before the update) (`tasks` itself does not count): `tasks.role_invalid`
  (`params`: `id`, `role`). The module's type must be on the object when the role is written:
  attach it before or together with the role;
- the step sets `status` of a task with a `role` to `done` or `cancelled`: `tasks.status_reserved`
  (`params`: `id`, `status`). An attached task ends only when the module detaches it, once its
  cause is gone; people work on it (`in_progress`, `waiting`, notes). This holds for everyone, the
  module's carrier and `complete` included. Tasks closed earlier are not stuck: only a write of
  `status` is held to it;
- `tasks:Task` is attached to or detached from an object that carries a type of another module
  (neither `tasks` nor `base`), and the order's identity may not write the whole object
  (`may(id, "write")`: every type it carries) nor runs as the carrier of one of those modules (or
  a drone of one): `tasks.part_reserved` (`params`: `id`, `modules`). The carrier of any module
  whose type the object carries counts, e.g. `tpl` on a `dms:Document` or `dms` on a `mail:Mail`.
  An object whose types the identity sees are each writable for it, but not the whole object,
  carries a type it cannot see and counts as another module's. `modules` names only the modules
  whose types the identity reads (empty when it reads none; also when the identity reads nothing of
  the object after the detach). Deleting
  the whole object is not checked; it needs the rights on every type it carries anyway. A task of
  one's own about such an object is a `tasks:Task` object of its own that refers to it with
  `concerns`;
- a task without a `role` at an object that carries a type of another module (also one the
  identity cannot see) is created, attached or linked under a parent: `tasks.part_not_allowed`
  (`params`: `id`, `type`, `parent`; `type` is a type of another module the identity reads, else
  the role of another module, else `null`). Through
  `parent` the object would become a part of the parent's whole and be read and deleted with it.
  Orders that only update such an object are not held to it;
- a subtask is linked under a task at an object that carries a type of another module (also one
  the identity cannot see), with or without a `role`, or under a task with a role of another
  module, also when it is created there at once (a `create` with `sameWholeAs`, a clone of a
  subtask: the kernel links `parent` inside the create without a link hook, so the create hook
  checks the parent, since 0.9.0-alpha.1): `tasks.subtask_not_allowed` (`params`: `id`, `type`, `subtask`; `type` is a type of
  another module the identity reads, else the role for a task known by its role, else `null`). The task
  belongs to that module, which detaches it once its cause is gone; subtasks would hold it.

**It writes the step's consequences**, one operation per order and only what is missing; each of
these writes runs the hooks again, and they find nothing more to do. The task's own attributes are
written in the identity of the step, which wrote the task part (a step that wrote other types only,
such as `tasks:Deadline`, leaves them); after a create or an attach by an identity that may create
the task but not write it, the carrier `tasks:system` writes them instead. The marker is written as
the carrier:

- closed (`done` or `cancelled`) by the step: a task that was open before (the marker shows it)
  gets `doneAt` unless the step wrote it, then the series step runs: the next occurrence is
  created at once when the closer owns the series generator and may create it, and `advancedAt`
  marks the closed occurrence. A closer without that right closes the task all the same; no
  occurrence is created, `advancedAt` stays empty, and the generator creates it at its next run.
  A rule that is used up (`COUNT`, `UNTIL`) only marks `advancedAt` and removes the generator. An
  unusable rule does not block the status change (`"skipped": "tasks.unsupported_rrule"` in the
  answer). `advancedAt` makes sure closing, opening and closing again, also within one order,
  never creates a second occurrence. From `done` to `cancelled` or back is no closing, nor is a
  task created closed: neither gets `doneAt` nor an occurrence;
- open (`open`, `in_progress`, `waiting`) but with `doneAt`: clears `doneAt`;
- not `waiting` but with `waitingFor`: clears `waitingFor`;
- open or with a `role` but without the marker `tasks:Open`: attaches it; closed without a role but
  with the marker: detaches it ([types](types.md#tasksopen)). Any step on the object counts, an
  update of `tasks:Deadline` or of another module's type included;
- `tasks:Task` detached: detaches `tasks:Open` and `tasks:Escalation` in the same order;
- **attaching again:** a `tasks:Task` that is attached again may bring back its old values on
  kernels up to 0.12.8. After an attach `onTaskStep` first clears, in the identity of the step,
  what the attach
  did not write of the task's run (`description`, `due`, `dueDate`, `deferredTo`, `followUpAt`,
  `plannedAt`, `doneAt`, `waitingFor`, `origin`, `recurrence`, `advancedAt`, `escalatedAt`) and
  opens a task brought back `done` or `cancelled` when the attach names no status. A role brought
  back is cleared only when the module's own carrier attaches;
- **a clone** (since 0.8.0-alpha.4): the kernel runs the create hooks for the clone and for each
  cloned subtask, with `op.op` = `"create"`, the values taken over in `op.types` and the parameter
  `clonedFrom` (the object's own source). The step then sets a status other than `open` to
  `open` (in the identity of the step, or as the module's account where the identity may create
  but not write the task), clears `waitingFor` with it, and attaches the marker. The role a clone
  takes over from its source unchanged is not held to who writes it (`tasks.role_reserved`): the
  clone chooses no role. The step reads the source (`clonedFrom`) for it, as the module's account
  where the caller cannot read it; a clone whose role differs from its source's, or whose source
  neither reads, is checked as any other write of the role. It is still held to the role's module being on the clone (`tasks.role_invalid`
  when the caller could not read that module's type, so the clone left it out).
  A clone holds only what its caller can see: the kernel leaves out link targets the caller cannot
  read, so a clone made by someone who cannot read some of the source's assignees or escalation
  targets (`assignees`, `escalateTo`) starts without them. This is intended: the clone is the new
  work of whoever cloned it, and it cannot copy whom its caller cannot see. The step adds nothing
  back; add them in the same order or later, with the right to read them.
  A clone carries no deadline (since 0.8.0-alpha.6; `tasks:Deadline` is `@noClone`): the step
  attaches none, and the clone of a task with a deadline is a plain task. Attach the deadline to
  the copy in the same order or later where the copy has one of its own (not through `types` of
  the clone, which the kernel refuses with `clone.unknown_type`); a weighted deadline
  belongs to one matter and must not stand twice in the deadline book.

**Where the carrier cannot read the object** (a room of another module that `tasks:system` holds
no profile in, a hidden object) the marker is not kept: it stays as it is, the answer says
`"marker": "not_readable"`, and a task closed there keeps holding its object open. Whether the
task was open before is then told by an empty `doneAt`. Facets a detached task leaves behind there
are detached in the identity of the step, which then needs `delete` on them; otherwise the kernel
refuses the order (`tasks:Open` requires `tasks:Task`). `checkTasks` does not see such objects
either. Give `tasks:system` a profile there, or keep tasks in rooms it reads.

**Another module's type attached** to an object with a task makes the task that module's: the step
refuses it when the task has no role and hangs under a parent (`tasks.part_not_allowed`), and when
the task has subtasks (`tasks.subtask_not_allowed`). Known limit: a type that a rule of another
module brings along (imprinted or implied with another type) runs no attach hook of its own, so
these two checks do not see it arrive, and the task stays in its tree.

So setting `status` to `done` by form, view, `PATCH` or file has the same effect as `complete`, and
setting it to `cancelled` closes the task the same way: a series goes on with its next occurrence.
A frozen object is left as it is.

## `checkTasks` (transaction hook)

Once at the end of every order that creates, updates, attaches, detaches or links a task, or
links a part to one (`part`), before the commit. The kernel passes the objects in `changed`
(`id`, `kinds`, `attached`, `detached`, `by`, `deleted`), in pages of at most 100, and runs the hook
as the carrier `tasks:system`, reading only: it writes nothing. The whole order is refused when, on
the end state of a task in `changed`:

- the task carries both `due` and `dueDate`: `tasks.due_and_due_date` (422, `params`: `id`). An
  order may pass through both while it moves a task from one to the other. A task that an earlier
  version wrote with `due` at noon UTC of its `dueDate` is not refused;
- the task has a `recurrence` that does not parse (blank counts as invalid):
  `tasks.unsupported_rrule` (`params`: `part`, `reason`);
- the task has a `role` that is not a profile name `<ns>:<name>`: `tasks.role_invalid`;
- the task has a `role` and a `recurrence`, a `parent`, subtasks, or a link of a series (`series`,
  `occurrences`, `current`, `currentOf`), or its parent task (when the carrier may read it) has a
  `role`: `tasks.role_not_allowed` (`params`: `id`, `with`: the end or `recurrence`; `parent` when
  the parent has the role). Linked and unlinked again within one order passes;
- `tasks:Task` was attached to an existing object in the order and the task has neither a `role`
  nor an assignee: `tasks.no_responsible` (`params`: `id`). Objects created in the same order are
  not checked for this;
- the marker `tasks:Open` does not match the task after the order created, updated, attached or
  detached something of it: present on a closed task without a role, or missing on an open task or
  one with a role: `tasks.open_marker` (`params`: `id`, `open`, `marker`). `onTaskStep` keeps it in
  step, so this only refuses an order that writes the marker by hand.

An order that only attached or detached types other than `tasks:Task` (the marker, another
module's type) is held to the marker only. Answer `{"ok": true, "checked", "page"}`. A deleted
object is skipped, and so is one the carrier cannot read (see above).

**Links the kernel ends** (since 0.8.0-alpha.7). Deleting an assignee, an escalation target, the
editor or an object a task concerns ends that link of the task (the ends are `@weak`, see
[types](types.md#reference-ends)); the task gets a version (of kind `reference` in its history),
and no link or unlink hook runs. `checkTasks` does not see the task either: it gets only what the
operations of the order change themselves, and the ended link is not one of them. The deleter
finds it in `_written.unlinked` where they may read the task. The module has no hook on these ends
and needs none: nothing it keeps depends on them. Losing the last assignee that way is therefore
not refused, with one exception: an order that attaches `tasks:Task` to an existing object and
deletes its only assignee in the same order is refused with `tasks.no_responsible`, since the end
state is checked on the attach. Otherwise the task stays open and unassigned; the record
`tasks:Escalation` keeps the IDs it named.

## Series

### `onSeriesStart` (filter hook)

When a task enters `@seriesRoot` (a rule was set). An occurrence (it has `series`) is ignored, as
is a template that already has its generator. Otherwise:

- the rule must parse (`tasks.unsupported_rrule`);
- the identity must be allowed to create a task beside the template (`tasks.series_needs_create`);
- the kernel creates a generator `{"name": "series:<template>", "rrule": "FREQ=HOURLY",
  "target": {"op": "tasks:advance", "params": {"series": "<template>"}}}` in the identity of the
  order, who becomes the series owner; a drone account cannot own one
  (`tasks.series_needs_person`).

Answer `{"changed": true, "series", "generator"}` or `{"changed": false}`. An error refuses the
order that set the rule.

### `onSeriesEnd` (filter hook)

When a task leaves `@seriesRoot` (rule emptied, or task deleted): removes the generator found by
its name. Answer `{"changed": true | false}`.

### `onTaskDelete` (object hook)

**Before deleting an object that carries `tasks:Task`**, on the state before the delete, in the
identity of the order:

- An open task does not go unseen: deleting an object with an open task (not `done`, not
  `cancelled`) is refused with `tasks.open_task_hidden` (422, `params`: `id`, nothing of the task)
  when the deleter cannot see `tasks:Task` on it, for instance a module's account deleting its
  own object or a person without a right on tasks. Whoever sees the task deletes it knowingly; a
  closed task goes with its object. The check asks the module's account whether the task is open,
  so it cannot apply where the module's account cannot read the object (an object hidden from it,
  one in a personal room): there the delete is left to the kernel's rights.
- The same holds for the subtasks below the object (since 0.9.0-alpha.1): they are deleted with it,
  and the kernel runs no `delete` hook for them. When the deleter cannot see `tasks:Task` on the
  object, the module's account walks its subtasks at every level; an open one the deleter cannot
  see refuses the delete with `tasks.open_task_hidden` (`params`: `id` of the object deleted,
  nothing of the subtask). A tree of more than 1,000 subtasks, or one not walked within 7 seconds,
  is refused the same way. A deleter who sees the object's task reads its subtasks through it.
- Everything else is left to the kernel (since 0.9.0-alpha.1): the right to delete at the object's
  room decides, under the kernel's rule of transition also for another module's object together
  with its task. Before, the module refused such a delete with `tasks.delete_reserved` unless the
  deleter could delete one of the other module's types. Since `tasks:worker` deletes only at the
  room `tasks`, a task beside a document in another room is deleted by whoever may delete at that
  room.
- A part of a frozen whole deleted on its own is left to the kernel, which refuses it
  (`object.frozen`).
- Detaching `tasks:Task` (which runs the type's `delete` hooks too) is not checked here but by
  `onTaskStep` (`tasks.part_reserved`).
- Deleting a top task deletes the subtasks under it with it, as parts of the whole, at every level.
  That includes old subtasks on another module's object, from before subtasks there were refused;
  parts deleted with a whole run no hooks of their own, so the check does not see them.

**After a task is deleted**, in the identity of the order. When a template is deleted, the module
unlinks its occurrences from the series where the deleter may write them, appending
`{"op": "unlink", "id": <occurrence>, "end": "series"}` to the deleting order, in orders of 100.
The occurrences stay as tasks of their own; the generator is removed by `onSeriesEnd` (the template
leaves `@seriesRoot`), and a run of `advance` that finds no template removes it as well. There is
no separate step "dissolve a series". The hook finds the occurrences in two ways:

1. **The template's end `occurrences`**: in the order that deleted the template, the kernel's
   `ends` still lists its links as they are now, with the rights the deleter had before the order;
   `series` is not weak, so those links stay until they are unlinked. Each occurrence that still
   shows the link, is not frozen and that the deleter may write (`write@tasks:Task`) is unlinked.
   This finds every occurrence the deleter may read.
2. **The kernel's `blockers`**, for the rest: references protect their target, so the kernel
   leaves the remaining links standing and refuses the order at its end, after the delete hooks,
   with 409 `object.referenced` while a live reference points at the template. The hook asks
   `blockers([template])` as the module's account (which reads every occurrence; the answer names
   at most 100), takes the references `series` of `tasks:Task` it has not looked at yet (those the
   deleter cannot read), unlinks those the deleter may write in the deleter's identity, and asks
   again until no occurrence is left that it has not looked at.

An occurrence the deleter may not write (or cannot read) is not unlinked, not even by the module's
account: it keeps pointing at the template, and the kernel refuses the delete of the template (`object.referenced`, naming that occurrence where the deleter
may read it). Such a template stays undeletable until `series` is unlinked at that occurrence:
someone who may write it unlinks it first, or in the same order before the delete
(`[{"op": "unlink", "id": <occurrence>, "end": "series"}, {"op": "delete", "id": <template>}]`).
A frozen occurrence keeps its reference, which holds nothing back.

- The hook never stands in the way of the delete (the kernel itself still may, see above): an end,
  an answer, an occurrence or a right it cannot read is passed over; a frozen occurrence, and one
  the deleter may not write, is left as it is and named in `left` where the deleter can read it.
- It looks at no more than 500 occurrences per delete (`UNLINK_MAX`), and at none after 7 s of the
  call (`UNLINK_UNTIL_MS`; a hook call has 10 s); the rest are counted in `more`. Those
  keep the template from being deleted, and the kernel
  refuses the order as a whole (`object.referenced`): everything the hook unlinked is rolled back
  with it, so deleting again gets no further. The way out for a template with more occurrences:
  unlink `series` at the occurrences first, in orders of their own (up to 100 unlinkings each,
  `[{"op": "unlink", "id": <occurrence>, "end": "series"}, …]`), until no more than 500 are left,
  or end the series' rule first (empty `recurrence`), then delete the template.
- It sends only unlinkings the kernel's own checks clear (the link is there, the occurrence is not
  frozen, the deleter may write it). One refused all the same, for instance where someone else
  holds a lock on an occurrence, fails the order, as any refused order of a hook does (409
  `lock.held`): delete the template again once the lock is gone.
- A dry run of the order (hooks run with it) shows the exact outcome; a list of blockers taken
  before the order names every occurrence, as it sees the state before the hooks.
- Detaching `tasks:Task` (which runs the type's `delete` hooks as well) changes nothing:
  `{"changed": false}`.
- A template deleted along with its parent task (as a part of the whole) runs no hook of its own
  (the kernel runs delete hooks only for the object the order names); the kernel ends its links.

Answer `{"changed", "unlinked": [ids], "left": [ids], "more"?}`.

### `advance`

Run hourly by the series generator in the owner's identity, with `{"series": "<template>"}`
(`tasks.bad_params` without it).

- The template no longer carries a rule (or has become an occurrence): the generator is removed,
  answer `{"series", "changed": false, "seriesEnded": true}`. A template the owner can no longer
  read fails with the kernel's error; a deleted template has lost its generator already
  (`onSeriesEnd`).
- The current occurrence is not closed (done or cancelled), or already advanced: `{"series", "changed": false}`.
- Otherwise the next occurrence is created: `{"series", "changed": true, "next", "due"}` (`dueDate`
  instead of `due` for a task due on a day), or
  `"next": null, "seriesEnded": true` at the end of the rule.
- Cases the module tells before writing are a success, not an error: `{"series", "changed":
  false, "next": null, "pending": true, "reason"}` with `reason` `no_room`,
  `parent_not_writable` or `protected` (since 0.9.0-alpha.3: the template or the current
  occurrence is write-protected, `protectedBy` of the kernel; the answer names that room as
  `room`). The kernel does not count them as failed runs, so the generator stays active and
  creates the successor at its first run after the rights fit or the protection is lifted.
  Completing the current occurrence (`complete`, or any other way of closing it) and `adoptSeries`
  answer the same `pending` with `reason: "protected"` and `room` when the owner of the generator
  would create the successor at once: creating it writes `current` at the template and
  `advancedAt` at the occurrence, and a refused write would fail the whole order the task was
  closed in. A protection set between that check and the write is refused with `room.protected`,
  and with it the whole order, as any refused write is.
- Refusals the module cannot foresee stay errors (for example `rights.denied` from gap 2 below or a
  timeout; a lock or `version.changed` counted as such only on kernel 0.12.0, from 0.12.1 they are
  conflicts that count as no failure). The kernel rests a generator after three failed runs in a
  row, until a tenant administrator resumes it (`POST /v1/generators/{id}/resume`; missed runs are
  not made up), and at once when its owner account is deactivated or deleted (then another account
  takes the series over with `adoptSeries`; resuming does not help).

Running it again changes nothing.

### `adoptSeries`

`POST /v1/modules/tasks/ops/adoptSeries` with `{"id": "<template>"}`: the caller becomes the
series owner.

| Check | Error |
|---|---|
| `id` given | `tasks.bad_params` (400) |
| the object is a task | `tasks.not_a_task` (404) |
| it is a template (has a rule, no `series`) | `tasks.not_a_template` (422; `params`: `id`, `series`; on an occurrence the hint says to adopt its template, whose id is in `series`) |
| the rule parses | `tasks.unsupported_rrule` (422) |
| caller may write the template | `tasks.adopt_needs_write` (404) |
| caller may create a task beside the template | `tasks.series_needs_create` (422) |
| caller is not a drone account | `tasks.series_needs_person` (422) |

Effect: a template without `current` (series from before `current` existed) gets it set to the
occurrence with the latest `due`; the existing generator, if any, is removed and a new one created
in the caller's identity; a current occurrence already closed gets its successor at once (unless it
carries a deadline). Answer `{"series", "generator", "replaced", "current"}`, plus `next` and
`due` or `dueDate` (or `seriesEnded`) when a successor was created.

### Frozen series

A frozen object cannot be changed any more. For series that means:

- **The template is frozen:** its `current` cannot move, so the series ends. `advance`, completing
  by the owner and `adoptSeries` remove the generator and answer `"next": null, "seriesEnded":
  true, "frozen": true`; `adoptSeries` creates no generator then. A current occurrence that is closed
  and not frozen itself gets `advancedAt` (the series ended with it).
- **The parent task of the current occurrence is frozen:** a frozen whole takes no new parts, and a
  successor without the parent is not created. Freezing the parent freezes the occurrence with it,
  so it can no longer be completed; the generator's next run ends the series the same way.
- **Only the completed occurrence is frozen:** the successor is created as usual, but the frozen
  occurrence gets no `advancedAt`; that it was advanced shows in `current` of the template. At the
  end of a rule (`COUNT`, `UNTIL`) only the generator is removed.
- The module does not see a parent task the identity cannot read (see the gaps below); such a
  parent cannot end the series.
- **An open current occurrence that is frozen** (under a template and parent that are not frozen)
  can never be completed, so the series stands still: its generator runs and answers
  `"changed": false`. Remove the generator by emptying the rule on the template, or let the series
  end by freezing the template.
- **Completing by someone other than the owner** under a frozen template answers `"pending": true`
  as usual: only the owner's generator looks at the series, and its next run ends it with
  `"seriesEnded": true, "frozen": true`.
- **A parent frozen while the next occurrence is being created** (after the module checked it, in
  another order or in the same order that completes the task) makes the kernel refuse the order
  with `object.frozen`. The kernel then aborts the whole order, completing included, whatever the
  module answers; nothing is written. Freezing the parent froze the occurrence with it, so a
  repeated `complete` fails the same way; the generator's next hourly run of `advance` finds the
  parent frozen and ends the series.

### Creating the next occurrence

One order, in the identity of whoever creates it, with `expectVersions` on the template and the
current occurrence (a concurrent change fails with `version.changed`; the next run retries):

1. `create` in the room chosen [below](#the-room-of-the-next-occurrence):
   - `tasks:Task` with `subject`, `description`, `status: "open"`, the new `due` (for a task due
     on a day `dueDate` instead, see below); `plannedAt`
     and `deferredTo` moved by the same distance as `due` (from noon UTC of `dueDate` for a task due
     on a day; dropped if the completed task had neither); nothing else is copied;
   - if the completed task had a deadline facet: `tasks:Deadline` with `direction`, `effect`,
     `basis` and `reminderAt` moved like `due`.
2. `link` `series` to the template.
3. `link` the same `assignees`, `concerns`, `parent` and `escalateTo` as the completed task, as
   far as the creator can read them.
4. Move the template's `current` to the new occurrence.
5. Set `advancedAt` on the completed task, unless it is frozen (then it gets no mark; that it was
   advanced shows in `current` of the template).

The new `due` is the first date of the rule strictly after the day of the completed task's `due`
(or of now, without `due`), at the same time of day. A task due on a day (`dueDate`) gets a
successor due on a day: `dueDate` is the day (UTC) of the rule's date, without `due`; the rule
counts from noon UTC of the former day. If there is none (`UNTIL` passed, or nothing
within 1,000 periods), or `COUNT` is reached (template plus occurrences), only `advancedAt` is
written (not on a frozen task) and the generator removed.

### The room of the next occurrence

Chosen in the identity that creates the occurrence, only from what it sees itself; the module reads
no room on its own account and calls no data source.

1. The rooms the view of the completed occurrence lists in `rooms` (on the kernel 0.12: the rooms the
   identity may read as rooms), without the module room `tasks-trays`: the first by id where the
   identity may create a task (`may(<room>, "create@tasks:Task")`).
2. A view that names `room` but no `rooms` (kernel 0.11): that room, unless it is `tasks-trays`, if
   the identity may create a task there or beside the occurrence. On the kernel 0.12 `room` is the
   first readable room or empty and adds nothing to step 1; a room refused in step 1 is not asked
   again.
3. Otherwise the module room `tasks`, named in the order, when asked beside the occurrence
   `may(<occurrence>, "create@tasks:Task")` says yes. The room itself is not asked about: the kernel
   answers that question only for rooms the identity may read as rooms, and an ordinary worker with
   rights in the root room reads only the root room itself. Whoever may create tasks in the root room may create them in
   `tasks`.
4. Otherwise there is no room: `complete`, `onTaskStep` and `adoptSeries` succeed and leave the next
   occurrence pending (`"next": null, "pending": true`); `advance` succeeds with `"pending": true,
   "reason": "no_room"`, which the generator's run log shows, and tries again at its next run.

**The parent.** Before it hangs the successor under the parent task of the completed occurrence, the
module asks `may(<parent>, "write@tasks:Task")` (write on the task part of the parent is what the
link needs). If the answer is no, no order is tried: `complete`, `onTaskStep` and `adoptSeries` succeed
with `"next": null, "pending": true, "reason": "parent_not_writable"`, and so does `advance`. The
parent is never dropped for this reason.

**Known gaps of 0.6.0**, until the kernel can create an object "in the same rooms" and "under the
same parent" as another (planned):

1. **The successor leaves the room of the occurrence** and is created in `tasks` for everyone who
   reads none of its rooms, which includes the ordinary worker with rights in the root room when
   the occurrence lies in another room (occurrences directly in the root room keep their successor
   there). Whoever
   has rights only at the room of the occurrence does not see the successor; rights in the root room
   still reach it. **This drift is permanent:** later versions create a successor where its
   predecessor lies, so a series advanced in 0.6.0 stays in `tasks` until a tenant administrator
   moves its current occurrence back by hand. **Assignments at the room `tasks` widen access:**
   whoever holds a profile there sees every successor that drifted there, also from rooms they do
   not reach otherwise. Do not assign profiles at the room `tasks` while 0.6.0 is installed.
2. **Completing can fail:** someone who may create tasks only in single rooms and does not read the
   room of the occurrence (for example a room below the one they are assigned at) is told yes beside
   the occurrence, but may not create in `tasks`; the kernel refuses the order with `rights.denied`.
   For the owner of the series this makes completing fail (also a status change, through the hook
   of that version);
   for others the next occurrence stays pending, and `advance` fails; after three failed runs in a
   row the generator rests until resumed.
3. **One room instead of all:** an occurrence that lies in several rooms gets a successor in one.
4. **Step 1 may choose a room the occurrence has only through its parent task;** the successor then
   gets its own placement there instead of in the occurrence's own room.
5. **Only `tasks-trays` itself is left out,** not rooms below it; this version keeps no rooms there.
6. **A parent the identity cannot read is left out:** the kernel hides the reference, so the
   successor is created without a parent, and nothing shows it.
7. **A parent the identity may read but not write** leaves the successor pending (above); `advance`
   reports it in its answer at every run and creates the successor once the right is there.

### Supported rules

| Part | Accepted |
|---|---|
| `FREQ` | `DAILY`, `WEEKLY`, `MONTHLY`, `YEARLY` (required) |
| `INTERVAL` | positive integer, default 1 |
| `BYDAY` | `MO`…`SU`, comma-separated; with an ordinal (`1MO`, `-1FR`, 1..5 or -5..-1) only for `MONTHLY` |
| `BYMONTHDAY` | 1..31 or -31..-1 (from the end of the month) |
| `UNTIL` | `YYYYMMDD` (end of that day) or `YYYYMMDDTHHMMSSZ` |
| `COUNT` | positive integer; counts the template and its occurrences |
| `WKST` | only `MO` |
| `RRULE:` prefix | accepted |

`BYDAY` and `BYMONTHDAY` together must both match. `YEARLY` takes neither. Dates that do not
exist (day 31 in a short month, 29 February) are skipped, as RFC 5545 requires. Computation is in
UTC. Any other part is refused with `tasks.unsupported_rrule`.

## `escalate`

Schedule, `FREQ=HOURLY`, as the module's carrier `tasks:system` (no parameters). Candidates, in
this order:

1. `tasks:Deadline` where `direction = 'against_us' and status != 'done' and status != 'cancelled'
   and escalatedAt.empty() and (reminderAt <= now() or (reminderAt.empty() and (dueDate < today()
   or due < now()))) and _frozen = false`, passing over deadlines that carry `tasks:Escalation`
   (its attributes are not known on `tasks:Deadline`: the facet is attachable to the task, not to
   the deadline);
2. `tasks:Task` where `(dueDate < today() or due < now()) and status != 'done' and status !=
   'cancelled' and escalatedAt.empty() and escalationAt.empty() and _frozen = false`, skipping
   tasks with a deadline facet (deadlines for us are therefore never escalated).

`escalationAt.empty()` leaves out tasks that carry [`tasks:Escalation`](types.md#tasksescalation),
`escalatedAt.empty()` those an earlier version escalated. A task due on a day (`dueDate`) is
escalated from the first run of the next day in the tenant's time zone (`today()`). A query the
kernel refuses ends only its own pass: it is named in `queryFailed` (`type`, `error`), the run
answers `stopped: "query"`, and the other pass and the migration still run.

**One transaction per task.** For each candidate the run opens a transaction of its own
(`begin-transaction`, kernel 0.13), writes one order into it and ends it: the order attaches
`tasks:Escalation` (`escalationAt` now, `escalationTargets` the IDs of `escalateTo`,
`escalationReason` `overdue` for an overdue task and for a deadline past its date, `reminder` for
a deadline whose reminder date came first) and links every `escalateTo` carrier that is not yet an
assignee to `assignees`. A task without targets only gets the record. Detaching the record arms a
task again.

- **A refusal holds back no other task.** When the kernel refuses the order or the end of a task
  (a lock another account holds, a right, a rule), that transaction is rolled back, the task is
  named in `failed` with the kernel's `error_id` and stays as it was, and the run goes on with the
  next one. The next run finds it again by the same condition. The run itself succeeds.
- **What can be told before writing is skipped and named:** a task gone since the query (`gone`),
  one frozen between the query and its transaction (`frozen`), one that is write-protected
  (`protected`, since 0.9.0-alpha.3: the kernel names the protecting room as `protectedBy` of the
  task, and the entry names it as `room`; no transaction is opened for it, and each run names it
  again until the protection is lifted), one the identity may not write
  (`not_writable`; only `write@tasks:Task` is asked, so a type of another module on the same task
  needs no right of the module's account). Frozen tasks are no candidates at all: a frozen overdue
  task or deadline is neither escalated nor named, in any run.
- **The start moves on.** Each pass (deadlines, then tasks) lists its candidates first (ids only,
  the first 5,000 by id, `ESCALATE_SCAN_MAX`, for at most 1.5 s from the start of the pass,
  `ESCALATE_LIST_MS`, so that a slow listing leaves time for the work on what it listed; the rest
  is listed by a later run). A
  list of more than 50 (`ESCALATE_ROTATE_MIN`) begins at a point that moves on by a 24th of the
  list each hour, as in `freezeClosed`: tasks held back for good at its start (write-protected
  ones, which stay candidates) do not take up every run, and every listed candidate is reached
  within a day of hourly runs. Candidates beyond the first 5,000 follow once earlier ones are
  escalated; with more than 5,000 tasks held back for good the run may not reach them.
- **No budget, a deadline instead.** The run begins no task once 4 s of the call's 10 s have passed
  (`ESCALATE_UNTIL_MS`) and answers `stopped: "deadline"`; the next run goes on with what is left,
  found by the same condition. A run whose transactions cannot be opened at all (the account's
  open transactions used up, a busy server) stops with that error id in `stopped` and writes
  nothing, the migration included. A tenant whose limit of a transaction's lifetime lies below the
  module's 60 s (`tx.bad_ttl`) gets transactions with the kernel's default lifetime.
- **Leftovers.** A call that ends between opening and ending a transaction (its deadline, a trap)
  leaves the transaction open until its own deadline (60 s). The next run first rolls back the
  module's open transactions of its account opened more than 15 s ago (`LEFTOVER_AGE_S`; a younger
  one may belong to a call that still runs) and reports their number as `leftovers`.

**The old form.** After escalating, with the rest of the call, the run turns tasks a version before
0.8.0-alpha.2 escalated (`escalatedAt.exists() and _frozen = false`) into the new form: it attaches
`tasks:Escalation` with `escalationAt = escalatedAt`, `escalationTargets` the task's `escalateTo`
and `escalationReason` `overdue` where the due date (or day) lies before `escalatedAt` or the task
has no deadline facet, else `reminder`, and clears `escalatedAt`. A task that carries the facet
already only loses `escalatedAt`.

- It works in sections: one transaction of up to 300 tasks (`MIGRATE_SECTION`), written in orders
  of 25, so a section is converted completely or not at all, and nobody waits on a large
  transaction. The migration writes orders for half of the time left when it begins until 9 s of
  the call (`MIGRATE_DONE_MS`, `migrate_until`): beginning at 0 s, until 4.5 s; at 4 s, until
  6.5 s. Then a section ends; the end checks each task (`checkTasks`) in the other half.
  The next run goes on: a converted task no longer matches the condition.
- One task the kernel refuses holds back no other, and is named at once in `migration.failed`
  (tried again by the next run):
  - A task locked by someone else (`lock.held`, or another temporary conflict: `value.reserved`,
    `order.retry`, `tenant.busy`) refuses only its order; the transaction stays open. The task the
    error names (`params.id`) is left out and the rest of the order written again at once; when
    the error names none, that order's tasks are written one order each, still in the section.
    The section goes on at its usual speed. No order is sent once the migration's window is over,
    retries included: the section then ends with what it wrote (each order wrote its tasks whole
    or not at all), and the rest follows in the next run.
  - An order the kernel refuses otherwise aborts the section: it is rolled back (counted in
    `discarded`), the 25 tasks of that order are tried one per transaction (for at most 1 s,
    `MIGRATE_ALONE_MS`, and never past 7 s of the call), and the section is written again from its
    start without the refused task.
  - A refused end discards the section as well: the task the error names is left out and the
    section written again; when it names none, the section's tasks are tried one per transaction
    as above.
  A task refused this way is not tried again in the same run. A task the module's account may not
  write (`not_writable`), or whose `escalatedAt` is no time (`unreadable`), is named in
  `migration.skipped`; a write-protected one in `migration.protected` (`{id, room}`, since
  0.9.0-alpha.3), converted by the first run after the protection is lifted.
- Frozen tasks keep `escalatedAt` for good. Until a task is converted, its `escalatedAt` counts as
  escalated: it is no candidate, and the view `escalated` shows both forms.
- Each converted task runs `onTaskStep` as an update by the module's account, with its usual
  consequences: a `doneAt` left on an open task and a `waitingFor` left on a task that waits no
  more are cleared, by the module's account.
- The same conversion runs first in the lifecycle hook
  [`migrateEscalations`](#migrateescalations-lifecycle-hook) of the upgrade; the schedule converts
  what the hook left. On a kernel that refuses requests of the module's own transactions while its
  lifecycle hooks run (`module.upgrade_pending`: every write of a task runs the module's hooks),
  the schedule does all of it. A refusal with `module.upgrade_pending` stops the migration at once
  (`migration.refused`, the error id in `stopped`); the refused section wrote nothing.

Answer `{"escalated": [ids], "skipped": [{"id", "reason", "room"?}], "failed": [{"id", "error"}],
"stopped": null | "deadline" | "query" | "<error_id>"}`; `room` only with the reason `protected`.
`skipped` and `failed` hold at most 50
entries (`REPORT_MAX`); `skippedCount` and `failedCount` give the number when there were more.
`"queryFailed": [{"type", "error"}]` names refused queries, `"migration": {"migrated", "sections",
"discarded", "skipped", "protected"?, "failed"}` (with counts alike; `protected` only when not
empty) is there when the run converted, tried to
convert or skipped tasks of the old form, and `"leftovers": n` when it rolled back open
transactions.

The carrier needs read and write on tasks (from `worker`), `create` on `tasks:Escalation`, read on
`base:Carrier` (to link assignees) and read on `base:Registered` (to tell a module's carrier in
`onTaskStep`). Run by any other identity (a request `POST /v1/modules/tasks/ops/escalate`, a call
from module code), `escalate` is refused with `tasks.module_account_only` (422) before it reads or
writes anything.

## `freezeClosed`

Schedule, `FREQ=HOURLY`, as the module's carrier `tasks:system` (no parameters). Closed tasks are
frozen 30 days after they were closed (`FREEZE_AFTER_DAYS`); then they cannot be reopened or
changed any more (open a new task instead), they are neither escalated nor continued as a series,
and a reference from them holds nothing back from being deleted (see the kernel's
[Freezing](https://github.com/i3cm-org/i3cm-base/blob/main/docs/developer/api.md#freezing)).

**Only whole trees.** Candidates are top tasks (no `parent`) without a role, closed and not frozen,
closed at least 30 days ago. The run queries them as the module's named filter
`@tasks:freezeCandidates` (`FREEZE_FILTER`), declared in `i3cm/module.ts` as:

```
parent.empty() and role.empty() and (status = 'done' or status = 'cancelled')
  and (doneAt <= now() - 30 days or (doneAt.empty() and _createdAt <= now() - 30 days))
  and _frozen = false
```

The kernel takes a reference end such as `parent` in a query only through a named filter alone; the
same text as a free `where` is refused (`query.path_not_allowed`). `doneAt` decides the 30 days, not the last change of the task; a task closed without `doneAt` (one
created closed) counts as closed since it was created. Before
freezing, the run reads the whole tree (the top task and its subtasks at every level) as the
module's account and skips it, naming the reason and the task that holds it back (`task`, when it
is not the top task):

| `reason` | when |
|---|---|
| `open` | a task of the tree is not closed (or the top task was reopened since the query) |
| `recent` | a task of the tree was closed less than 30 days ago |
| `running_series` | a task of the tree is the template or the current occurrence of a series that has not ended, or an occurrence whose template the module's account cannot read. A series has ended when its template is frozen, its rule was cleared, or its current occurrence is closed and marked `advancedAt` (end of `COUNT` or `UNTIL`). The template of a running series is frozen only after the series ended; earlier occurrences are frozen as usual |
| `role` | a subtask carries a role (a module's task is detached, not closed) |
| `foreign` | the object of a task of the tree carries a type of another module, also one the module's account cannot see (it may write every type it sees, but not the object as a whole) |
| `too_large` | the tree has more than 200 tasks (`FREEZE_TREE_MAX`) |
| `not_freezable` | the kernel says the module's account may not freeze the top task (`may(id, "freeze")`: a right missing, a block, a part held open by a type marked `@noFreeze`). The account holds `freeze` only in the module's rooms `tasks` and `tasks-trays`, so a tree that lies only in other rooms is skipped with this reason |
| `protected` | a task of the tree (the top task or a subtask read) is write-protected (since 0.9.0-alpha.3): the kernel would refuse the freeze. The entry names the protecting room as `room`; the first run after the protection is lifted freezes the tree |
| `gone` | the task is gone since the query |

A subtask is never frozen on its own: a tree with one open or recently closed task waits as a
whole, and the next run finds it again. A subtask frozen earlier (by someone else) stays as it is
and is not looked into. A tree frozen already is left alone.

**One transaction per tree.** Each tree is frozen in a transaction of its own: begin, one order
`{"op": "freeze", "id": <top task>}`, end. The kernel freezes the top task with all its parts.
A tree the kernel refuses (a lock someone holds, a right) is rolled back, named in `failed` with
the kernel's `error_id`, and found again by the next run; the other trees go on.

- **The kernel's answer first.** For each candidate the run asks `may(id, "freeze")`; where the
  kernel says no, the tree is still read to name the reason (an open subtask holds it open), and
  only a tree that shows none is `not_freezable`.
- **The start moves on.** The run lists up to 5,000 candidates (`FREEZE_SCAN_MAX`) and starts at a
  point that moves on by a twenty-fourth of the list each hour (`FREEZE_ROTATION`), once round the
  list a day, so trees held back
  for good (a running series, another module's type, outside the module's rooms, too large) do not
  take up every run. With more than 5,000 such trees the run may still not reach the rest.
- **A deadline, not a budget.** The run begins no tree, and stops reading one, once 4 s of the call
  have passed (`FREEZE_UNTIL_MS`), and answers `stopped: "deadline"`; the next run goes on with
  what is left, found by the same condition. The runs after an upgrade thus freeze the old stock in
  pieces, as many trees as fit into 4 s per hour. A tree costs about 130 ms on a real kernel (the
  reads of the tree and a transaction of its own), so a run freezes about 30 trees, some 700 a day.
  A tenant that closes more top tasks than that a day falls behind; the run's answer shows it
  (`stopped: "deadline"` in every run).
- A run whose transactions cannot be opened stops with that error id in `stopped`; a query the
  kernel refuses ends the list with `stopped: "query"` and `queryFailed`; the candidates listed
  before are still handled.
- **Leftovers** are rolled back first, as in `escalate` (`leftovers`).

Answer `{"frozen": [ids], "skipped": [{"id", "reason", "task"?, "room"?}], "failed": [{"id", "error"}],
"stopped": null | "deadline" | "query" | "<error_id>"}`; at most 50 entries per list, with
`frozenCount`, `skippedCount` and `failedCount` when there were more; `queryFailed` and
`leftovers` only when there is something to report.

The carrier needs read on tasks (from `worker`) and `freeze` on `tasks:Task`, `tasks:Deadline` and
`tasks:Escalation`: the kernel asks `freeze` on each explicit type of the object, and the right on
the top task covers its subtasks. It holds `freeze` only in the module's rooms `tasks` and
`tasks-trays`, never at `root` (where freezing a whole object may be decided by a right on one of
its types at its room, a right at `root` would reach every object a task hangs on): trees in other
rooms are skipped (`not_freezable`) and stay changeable until someone with a right there freezes
them. It holds no `freeze` on types of other modules, so a task whose
object carries one is skipped (`foreign`) and never frozen by this module. Run by any other identity,
`freezeClosed` is refused with `tasks.module_account_only` (422) before it reads anything.

## `unlinkRoleSeries` (lifecycle hook)

Since 0.7.0-alpha.11. Runs once per tenant when the module is activated or a new version of it
arrives, as `tasks:system`, inside the order of the module sync, in the kernel's sections of a
lifecycle hook. Since 0.8.0-alpha.4 it unlinks each task in a transaction of its own; on a kernel
that refuses such transactions while the lifecycle hooks run (`module.upgrade_pending`), or on
which none opens, it unlinks in the order of the section as before. Up to 0.7.0-alpha.9 a task with a
`role` could be linked with a series by hand; from 0.7.0-alpha.10 the module refuses every change
of such a task. The hook removes these links:

- an `upgrade` from a readable version of 0.7.0-alpha.11 or later ends at once (`{skipped:
  "current"}`): the hook ran then already. A tenant on 0.7.0-alpha.10, which refuses the links but
  did not remove them, gets the scan;
- otherwise it reads the tasks in sections that stay well within the kernel's time limit (at most
  500 tasks, 200 tasks with a role and 10 orders each; the kernel commits each section and calls
  the hook again with `state`), and for each task with a `role` unlinks the ends `series`,
  `occurrences`, `current` and `currentOf` in a transaction of its own (begin, one order, end).
  The tasks at the other end stay as they are (an occurrence loses its `series`). A section that
  runs twice finds nothing left;
- an unlinking the kernel refuses (such as `lock.held` for a locked task) is named in `failed`
  and holds back neither the other tasks nor the upgrade; the task keeps its links for good: the
  hook does not run again for this version (a later `upgrade` from 0.7.0-alpha.11 or later ends at
  once), so unlink the ends named above at such a task by hand once the cause is gone;
- the first refusal of the transactions as such (`module.upgrade_pending`), or a transaction that
  does not open, switches the hook to the order of the section for that task and the rest of the
  run (`mode: "order"`, handed on as `state.direct`); so does a task the order of the sync already
  wrote (`tx.written_in_order`), for that task alone. There an unlinking the kernel refuses fails
  the whole section, although the hook catches it: the kernel fails the outer order with any
  refused inner one. The module sync then stays undone (the module answers
  `module.upgrade_pending`) until the cause is gone, and the next sync goes on with that section;
- a task the hook cannot read is named in `failed` with its error and left as it is;
- a frozen task keeps its links and is counted in `frozen`. It cannot be changed anyway;
- a link to a task the carrier cannot see (hidden) is not found and stays; `checkTasks` does not
  see it either, so the task can still be changed;
- a link the kernel would refuse to end because of a protection (`protectedBy`, since
  0.9.0-alpha.3) stays and is named in `protected` (`{id, end, task?, room}`), so that a
  protection never fails a section or holds the upgrade back, also in `mode: "order"`. Ending a
  link needs write at its datum end only: the ends `series` and `current` are written at the task
  itself, a link at `occurrences` at the occurrence (its `series`) and one at `currentOf` at the
  template (its `current`). So a write-protected task keeps `series` and `current` but loses its
  links at `occurrences` and `currentOf`, each ended on its own (`target`), and a link written at a
  write-protected other task (`task`) stays. A link at a frozen other task stays too and is named
  in `failed` with `object.frozen`. The daily [`repairTrays`](#trays-since-090-alpha1) ends what is
  left once the protection is lifted.

It answers `{unlinked: [{id, ends}], failed: [{id, error}], frozen, protected?, mode}` for its
section (`mode` `transaction` or `order`), with `more: true` and `state: {after, direct?, report}`
while tasks are left. Its last answer carries `report` (see [Hook reports](#hook-reports)):
`{unlinked, failed, frozen, protected: [{id, end, task?, room}], protectedCount?}` over all sections. Tasks
without a role are not touched, series included.

## `markOpenTasks` (lifecycle hook)

Since 0.8.0-alpha.1. Runs when the module is activated or a new version of it arrives, as
`tasks:system`, inside the order of the module sync. It attaches the marker `tasks:Open` to every
task that is open or has a `role` and does not carry it yet (tasks of earlier versions). Until the
hooks ran for the installed version the kernel runs no order of others that would run the module's
hooks (`module.upgrade_pending`), so after it every open task the carrier can read carries the
marker.

- an `upgrade` from 0.8.0-alpha.1 or later ends at once (`{skipped: "current"}`);
- otherwise it reads the open tasks and those with a role (all tasks on a kernel that refuses
  that filter) in sections of at most 500 tasks and 10 orders, one marker each, well within the
  kernel's time limit for an order; the kernel commits each section and calls the hook again with
  `state`. A section that runs twice finds nothing left;
- a frozen task is left out and counted in `frozen`: it cannot change any more. A marker the kernel
  refuses (such as `lock.held`) fails the whole section, although the hook catches it and names
  the task in `failed`: the kernel fails the outer order with any refused inner one. The sync then
  stays undone until the cause is gone and starts again at that task;
- a task the carrier cannot read is not found and stays without the marker;
- since 0.9.0-alpha.3 each task without the marker is read first (at most 200 per section): a
  write-protected one (`protectedBy`) is left out and named in `protected` (`{id, room}`), so that
  a protection never fails the section; one that cannot be read any more is named in `failed`.
  The daily [`repairTrays`](#trays-since-090-alpha1) marks such a task once the protection is
  lifted; until then the protection keeps it from being written or frozen anyway.

It answers `{marked: [ids], frozen, failed: [{id, error}], protected?}` for its section, with
`more: true` and `state: {after, report}` while tasks are left. Its last answer carries `report`:
`{marked, failed, frozen, protected: [{id, room}], protectedCount?}` over all sections.

## `migrateEscalations` (lifecycle hook)

Since 0.8.0-alpha.4. Runs when the module is activated or a new version of it arrives, as
`tasks:system`, after `unlinkRoleSeries` and `markOpenTasks`. It converts tasks a version before
0.8.0-alpha.2 escalated (`escalatedAt`) into `tasks:Escalation` exactly as the hourly
[`escalate`](#escalate) does ("The old form": same conditions, sections of one transaction of up
to 300 tasks in orders of 25, each section converted completely or not at all, the same handling
of refused tasks), but during the upgrade, so the view `escalated` shows one form as soon as the
module answers again instead of after some hourly runs.

- The first call writes nothing: with no task of the old form left it ends at once (`{migration:
  "none"}`, also on a new tenant); otherwise it answers `more`, so that the kernel commits what the
  hooks before it wrote and calls it again in an order of its own that holds no task a
  transaction would have to wait for.
- Each further call converts for the time of one call (the window of the hourly run: orders until
  half of what is left until 9 s, the ends of the sections in the other half) and answers `more`
  while tasks of the old form are left and the call converted some.
- It leaves the rest to the hourly run, named in `deferred`, after 12 calls or 2 minutes from its
  own first call (`budget`; the hooks before it are not counted), when a call converts nothing (`no_progress`: only tasks the account may not
  write or that the kernel refused are left), when no transaction opens or a query is refused (the
  error id), and on a kernel that refuses the module's transactions while its lifecycle hooks run
  (`module.upgrade_pending`; the refused section wrote nothing, `migration.refused` is `true`). The
  hook never fails the upgrade. While it runs the module answers nothing else in the tenant, which
  is why its time is bounded.
- Open transactions of the module's account older than 15 s are rolled back first (`leftovers`).

- A write-protected task (`protectedBy`) is left out and named in `migration.protected`
  (`{id, room}`); a call that converted nothing else ends the hook (`no_progress`), and the hourly
  run converts the task once the protection is lifted.

It answers `{migration: {migrated, sections, discarded, skipped, protected?, failed, refused?}}`
for its call, with `more: true` and `state: {since, report}` while it goes on and `deferred` when
it leaves the rest. Its last answer carries `report`: `{migrated, skipped, failed, protected: [{id,
room}], protectedCount?}` over all calls (each protected task once).

## Hook reports

Since 0.9.0-alpha.3 (kernel feature `hook-report`) the last answer of the lifecycle hooks
`unlinkRoleSeries`, `markOpenTasks`, `setUpTrays` and `migrateEscalations` (the one without
`more`) carries `report`: the totals of the hook over all its sections, carried from section to
section in `state.report`, with the write-protected tasks or holders it passed over (`protected`,
at most 50 entries, none twice; `protectedCount` when there were more). Only the 50 entries kept
are compared: beyond them a task met again in a later section (the escalation migration reads a
task it passed over again) counts again, so `protectedCount` may count a task more than once. The
kernel logs it at
`info` and puts it into the tenant's sync report under `modules`. A hook that ends at once
(`{skipped: "current"}`, `{migration: "none"}`) reports nothing. The reports hold ids and counts
only, no names.

Write-protected tasks never leave the module held in a tenant (`module.upgrade_pending`): the
hooks read each task before they write it and pass over one with `protectedBy`, and the schedules
catch up once the protection is lifted: `repairTrays` (daily) sets the marker and unlinks series
links, gives a holder its trays; `escalate` (hourly) converts the old escalation form.

## Trays (since 0.9.0-alpha.1)

The module keeps two rooms per holder of tasks under `tasks-trays`, of the room kinds `tasks:tray`
(also a `base:Folder`) and `tasks:watch`, recorded in `tasks:Tray` on the holder
([0016](../decisions/0016-trays-as-room-kinds-with-seats.md)). The placement rules `tray`
(`assignees.taskRoom`) and `watch` (`escalateTo.watchRoom`) place the tasks; the module only sets the
trays up, in one order of its account (the local names carry the holder's id, since the kernel keeps
local names for every order of a frame and the migration writes several trays in one):

```json
[
  { "op": "create", "ref": "taskRoom-<holder>", "room": "tasks-trays",
    "types": { "base:Room": { "name": "tasks", "kind": "tasks:tray" }, "base:Folder": {} } },
  { "op": "create", "ref": "watchRoom-<holder>", "room": "tasks-trays",
    "types": { "base:Room": { "name": "watch", "kind": "tasks:watch" } } },
  { "op": "attach", "id": "<holder>", "type": "tasks:Tray", "values": { "traySince": "<now>" } },
  { "op": "link", "reference": "tasks:Tray.taskRoom", "from": "<holder>", "to": "taskRoom-<holder>" },
  { "op": "link", "reference": "tasks:Tray.watchRoom", "from": "<holder>", "to": "watchRoom-<holder>" },
  { "op": "seat", "room": "taskRoom-<holder>", "seat": "holder", "holder": "<holder>" },
  { "op": "seat", "room": "watchRoom-<holder>", "seat": "holder", "holder": "<holder>" }
]
```

A holder that already has `tasks:Tray` gets nothing. A delegated account (an agent acting on behalf
of a person) gets no tray; the kernel keeps such an account where the module's account does not
read it, and a holder the module's account cannot read gets no tray either. Nor does a deactivated
account (`deactivated` on `base:Account`, from kernel 0.13.0-beta.6 on): it takes no seat it does
not hold yet. Assigning a task to it goes through and gives it no access; once it is active again
it gets its tray from the daily `repairTrays` (since 0.9.0-alpha.3 also without open tasks) or at
its next assignment.
An account deactivated after it got its tray keeps it (the kernel keeps a seat it holds). Nor does
a write-protected holder (`protectedBy`, since 0.9.0-alpha.3), which takes no attached type: the
assignment goes through, and the daily `repairTrays` gives it its trays once the protection is
lifted. While the module's room `tasks-trays` is write-protected
(`room-protection` of the kernel names it or a room above it), no holder gets a tray: the hooks
answer `{tray: "none"}` and the assignment goes through; `repairTrays` catches up once the
protection is lifted.

When the kernel refuses the order, the hook fails. In a hook the kernel answers with the error of
the order it refused (for example `seat.holder_invalid` or `tx.unsupported`); `tasks.tray_failed`
(409, `params`: `holder`, `error`: the kernel's `error_id`) is what the module returns, which an
operation called by route passes on. The kernel writes no rooms and seats inside an explicit
transaction (`tx.unsupported`): an order in such a transaction that gives a holder its first tray
fails this way.

- **`ensureTray`** (object hook, after a link at `assignees` or `escalateTo`, acting as
  `tasks:system`): the trays of the linked holder.
- **`trayForAccount`** (object hook, after creating a `base:PersonAccount`, acting as
  `tasks:system`): the trays of the new account. Answers `{tray: "created" | "exists" | "none"}`.
- **`setUpTrays`** (lifecycle hook at `activate` and `upgrade`, after `markOpenTasks`): in sections,
  first every person account, then the holders of open tasks (`@tasks:held`). Each section answers
  `{more: true, state: {phase, after}}` until the last answers `{trays, tasks}`. A holder too big
  for one order (`OVERSIZED` placements) is left out and named in `oversized` (`[{holder,
  placements}]`), one the module's account cannot read in `failed` (`[{holder, error}]`), a
  write-protected one in `protected` (`[{holder, room}]`, since 0.9.0-alpha.3): a failed
  lifecycle hook would lock the module in the tenant. While `tasks-trays` is write-protected it
  sets up nothing and ends at once with `{trays: 0, tasks: 0, protectedRooms: [{room,
  protectedBy}]}`; `repairTrays` sets the trays up once the protection is lifted. Its last answer
  carries `report` (`{trays, failed, oversized, protected, protectedCount?, protectedRooms?}` over
  all sections, see [Hook reports](#hook-reports)). An upgrade from 0.9.0-alpha.1 or later answers `{skipped: "current"}`
  without reading.
- **`repairTrays`** (schedule, daily, as `tasks:system` only, else `tasks.module_account_only`):
  gives trays to holders that miss one, deletes tray rooms whose holder is gone (together with the
  absences left in them; the seat groups and their assignments end with the room) and absences that
  ended more than 30 days ago. A room is deleted in the open order after the kernel's trial delete
  (`blockers`) found nothing in the way, since a room cannot be deleted inside an explicit
  transaction; a room that holds anything else is named in `notEmpty`. It looks at the first 500
  rooms below `tasks-trays` only (the kernel lists no more). A write-protected holder gets no tray
  and is named in `protected` (`[{holder, room}]`, only when not empty). While `tasks-trays` is
  write-protected it sets up, takes down and cleans up no tray; a write-protected tray room is not
  deleted. Both are named in `protectedRooms` (`[{room, protectedBy}]`, only when not empty), and
  the run goes on with the rest.

  Since 0.9.0-alpha.3 it also does on tasks what the lifecycle hooks passed over (a write-protected
  task, one they could not read or write), first and with a budget of its own, so that the tray
  work can neither starve nor fail it: it attaches the marker `tasks:Open` where it is missing and
  ends the series links of tasks with a role (as `unlinkRoleSeries` does, protected links
  excepted). The query hits over open tasks and tasks with a role are cheap and read from the
  query alone, at most 5,000 per run (`REPAIR_SCAN_MAX`); only a task that needs work is read one
  by one (at most 200, `REPAIR_TASK_READS`) and written in a transaction of its own (at most 20,
  `REPAIR_TASK_WRITES`), and nothing begins after 2.5 s from the start of the pass
  (`REPAIR_TASKS_MS`). The id space is cut into windows of about 2,500 hits each (estimated anew
  each day from the first page of the query; ids are random), at most 4,096, and each day reads
  the next window: a window normally comes every ⌈hits / 2,500⌉ days (every day up to 2,500 hits,
  every fourth for 10,000); an estimate that changes between days can shift the windows. A window
  with more tasks to work on than a run may read (200) or write (20) is finished only in part
  (`truncated`). So that tasks which never make progress (write-protected ones, refused ones) do
  not hold back those behind them for good, each visit of a window starts a 16th of it further on
  (`REPAIR_STARTS`) and wraps around to its beginning: such tasks delay the rest by some visits,
  not for good. A frozen task is left alone; a write-protected one is read
  before it is written, passed over and named in `tasks.protected`; one the kernel refuses in
  `tasks.failed`. A refused query ends the pass with `stopped: "query"` and `queryFailed`, and the
  run goes on with the trays. Running it again changes nothing.

  Once the holders of open tasks are through, it also gives trays to person accounts that lack
  one without holding open tasks (an account active again, a tray `setUpTrays` could not give
  while `tasks-trays` was protected), from the day's start point, at most 5,000 accounts
  (`ACCOUNT_HITS_MAX`; an account whose query hit shows its tray costs no read) and nothing after
  4.5 s of the call (`REPAIR_ACCOUNTS_UNTIL_MS`, so that the tray writes, the clean-up and the
  expired absences keep the rest of the call), within what is left of the reads and the budget. `accounts: {truncated, queryFailed?}` is answered only when that
  pass did not get through; the next day goes on. Only a run that gave no tray cleans up.

  Answers `{created, removed, rooms, expired, expiredFailed, scanned, truncated, roomsMore,
  oversized, notEmpty, failed, accounts?, protected?, protectedRooms?, tasks}`, with `tasks: {scanned,
  marked, unlinked, window, windows, truncated, protected: [{id, end?, task?, room}], failed: [{id,
  error}], stopped?, queryFailed?}` (lists of at most 50 entries, `protectedCount` and
  `failedCount` when there were more; `stopped` `query` or the error id when no transaction
  opens).

## Absences (since 0.9.0-alpha.1)

`tasks:Absence` lies in its holder's task tray ([types](types.md#tasksabsence)), as an object of its
own and in that room only; an absence attached to another object, or lying in a second room, belongs
to no tray. While one runs
(`from <= today <= until`, in the tenant's time zone), its `deputy` sits on the seat `deputy` of that
tray.

- **`checkTasks`** (transaction hook) also checks every absence created, updated or attached in the
  order: it lies in a person's task tray (`tasks.absence_misplaced`), `until` is not before `from`
  (`tasks.absence_dates`), the deputy is another person's account or an agent's account (not a
  group, not a drone's account, not a host's controller account, `purpose: "host"`; any other
  `purpose` is a free label) that
  is neither delegated nor deactivated (`tasks.deputy_invalid`,
  `params.reason`: `holder` or `unknown` to the writer: the check reads as the module's account,
  which need not be what the writer reads, so it names no reason but `holder` to anyone but the
  module's account (since 0.9.0-alpha.3; `onAbsence` already told the writer the reason it may
  read when it wrote the absence, so this check catches what changed since, such as a deputy
  switched off inside an explicit transaction); the module's
  account decides, so a person names a deputy whose account it does not read), and no delegated account wrote it (`tasks.deputy_by_agent`). An account that wrote
  it and that `tasks:system` cannot read counts as delegated: the kernel keeps an invited agent's
  account where module accounts do not read it.
- **`onAbsence`** (object hook, after create, update and delete of an absence, acting as
  `tasks:system`): syncs the deputies of the absence's tray at once, in the order that wrote it.
  Answers `{seated, unseated}`, or `{skipped: "gone" | "no_tray"}`. The kernel lets the hook read
  an absence deleted in the order, so deleting one unseats its deputy at once. The deputy's reason
  (`tasks.deputy_invalid`) is one of `holder`, `unknown`, `group`, `delegated`, `deactivated`, as far
  as the writer reads the deputy's account (otherwise `unknown`; an object that is no person's or
  agent's account is always `unknown`). A delegated account neither writes nor deletes an absence
  (`tasks.deputy_by_agent`, since 0.9.0-alpha.3 also for a delete): the holder's profile gives an
  agent the person invited `delete` on absences, and before, deleting a future absence went through
  while a running one failed with the kernel's `grant.reserved`.
- **`syncDeputies`** (schedule, hourly, as `tasks:system` only, else `tasks.module_account_only`):
  for every tray an absence that has begun and is not deleted lies in (also when it lies in more
  than one room: such an absence seats no deputy, and the one it seated goes), seats whoever should
  sit and unseats whoever should not, one order per tray in the open order: seats are memberships,
  which the kernel does not write inside an explicit transaction. Deputies that may not stand in
  (see `checkTasks` above, deactivated ones included) are passed over before any seat is written,
  so a refusal is left only for an account switched off in between (the next run passes it over),
  which aborts the run. A tray whose room is write-protected (`room-protection` of the kernel, the
  room itself or one above it) and whose seats would change is left as it is and named in
  `protectedRooms` (`{room, protectedBy}`, since 0.9.0-alpha.3) until the protection is lifted;
  the other trays go on. It reads at most 2,000 running absences. Answers
  `{trays, seated, unseated, failed, passedOver, protectedRooms?}` (`failed`: trays whose deputies could not be
  read, and rooms shown as the task room of more than one holder; `passedOver`, since
  0.9.0-alpha.3: every running absence whose deputy may not stand in, as `{room, absence, deputy,
  reason}` with `room` the tray and `reason` one of `holder`, `unknown` (gone, or not readable by
  the module's account), `group`, `not_account`, `delegated`, `deactivated`; named every hour while
  the absence runs; at most 50 entries, `passedOverCount` when there were more).

The seats are read through the kernel's host function `seat-holders` (the direct holders of the
seat `deputy`; the module's account reads every tray).

## Ends that hold at most one object

The kernel this version needs (0.13.0-beta.5 or later) checks the maximum of a reference end at the link:
a second link at an end that holds at most one object is refused, and an order replaces the object
with `unlink` and `link` or with `link` and `replace: true`. Earlier kernels checked only at the end
of the order, so a hook could see two objects there. As a second line, the module never takes the
first of several objects as "the" object: wherever it reads `parent`, `series` or `current` of a
task, or the holder of a task tray (`taskRoomOf` of its room), to decide something, two or more
objects refuse with `tasks.end_ambiguous` (409, `params`: `id`, `end`). Places where the module only
asks whether such an end is empty are not affected; links of `parent` are checked on the link's own
other end, which the kernel names.

Where this applies (since 0.9.0-alpha.1): `complete`, `advance`, `adoptSeries` and `onTaskStep`
(the template of a series and its current occurrence), `onTaskStep` and `checkTasks` (the parent of
a task), `onTaskDelete` (an occurrence of a deleted template that shows a second series),
`freezeClosed` (whether a tree keeps a series going), and `onAbsence`, `checkTasks`, `syncDeputies`
and `repairTrays` (the holder of the tray an absence lies in).

## Errors

| `error_id` | Status | When |
|---|---|---|
| `tasks.bad_params` | 400 | a required parameter is missing, or `complete` got more than `id` |
| `tasks.not_a_task` | 404 | the object is not a task |
| `tasks.unsupported_rrule` | 422 | the rule has parts the module does not support (`params`: `part`, `reason`) |
| `tasks.no_room` | 422 | there is no room the next occurrence of a series may be created in (internal: `complete`, `onTaskStep` and `adoptSeries` turn it into `"pending": true` without a reason, `advance` into `pending` with `reason: "no_room"`) |
| `tasks.due_and_due_date` | 422 | the task carries both `due` and `dueDate` at the end of an order; clear one in the same order (`params`: `id`) |
| `tasks.status_reserved` | 422 | a task with a `role` set to `done` or `cancelled` (`params`: `id`, `status`) |
| `tasks.role_reserved` | 422 | `role` of another module's object written by someone other than that module's carrier, or a role of another module changed or cleared by anyone else (checked before the update; the value it has passes) (`params`: `id`) |
| `tasks.role_invalid` | 422 | `role` is not a profile name of a module whose type the object carries (`params`: `id`, `role`) |
| `tasks.role_not_allowed` | 422 | a task with a `role` has a rule, a parent, subtasks or a link of a series, or a subtask is hung under it (`params`: `id`, `with`; `parent` in the second case) |
| `tasks.part_reserved` | 422 | `tasks:Task` attached to or detached from an object carrying another module's type by someone who may neither write the whole object nor runs as the carrier of one of those modules (`params`: `id`, `modules`); also `tasks:Task` detached from a task with a role of another module by anyone but that module's carrier (checked before the detach) |
| `tasks.module_account_only` | 422 | `escalate`, `freezeClosed`, `syncDeputies` or `repairTrays` run by any identity but the module's account `tasks:system` |
| `tasks.waiting_for_needs_waiting` | 422 | `waitingFor` written with a new value while the task's resulting status is not `waiting` (`params`: `id`, `status`); write `status: "waiting"` in the same step. An empty or blank text counts as no value, as `null` does |
| `tasks.tray_failed` | 409 | the kernel refused the order that sets up a holder's trays (`params`: `holder`, `error`) |
| `tasks.not_a_holder` | 422 | a task assigned or escalated to an object that takes no tray, neither an account nor a group (`params`: `holder`) |
| `tasks.tray_conflict` | 409 | the holder got its tray from another order at the same time; repeat the assignment (`params`: `holder`) |
| `tasks.absence_misplaced` | 422 | an absence that does not lie in a person's task tray (`params`: `id`) |
| `tasks.absence_dates` | 422 | an absence whose `until` is before its `from` (`params`: `id`) |
| `tasks.deputy_invalid` | 422 | an absence names a deputy that may not stand in (`params`: `id`, `deputy`, `reason`) |
| `tasks.deputy_by_agent` | 422 | an absence written or deleted by an account an agent uses on behalf of a person (`params`: `id`) |
| `tasks.open_task_hidden` | 422 | an object with an open task deleted by an identity that cannot see `tasks:Task` on it (`params`: `id`); close or detach the task first, or let someone who sees it delete the object |
| `tasks.part_not_allowed` | 422 | the task part of another module's object was hung under a task (`params`: `id`, `type`, `parent`) |
| `tasks.part_not_deletable` | 422 | an existing task was hung under a parent the identity may delete, while it may not delete the task itself (`params`: `id`, `parent`) |
| `tasks.subtask_not_allowed` | 422 | a subtask was hung under the task of another module's object (`params`: `id`, `type`, `subtask`) |
| `tasks.escalation_reserved` | 422 | `tasks:Escalation` updated by someone other than the module's account; detaching it stays open (`params`: `id`) |
| `tasks.escalated_at_reserved` | 422 | `escalatedAt` set to a value; only clearing it (`null`) is allowed (`params`: `id`) |
| `tasks.open_marker` | 422 | the marker `tasks:Open` does not match the task at the end of an order (`params`: `id`, `open`, `marker`) |
| `tasks.no_responsible` | 422 | `tasks:Task` attached to an existing object without `role` and without assignees (`params`: `id`) |
| `tasks.parent_not_writable` | 422 | the next occurrence cannot be hung under the parent task, which the identity may read but not write (internal: `complete`, `onTaskStep`, `adoptSeries` and `advance` turn it into `pending` with `reason: "parent_not_writable"`; `params`: `parent`) |
| `tasks.series_needs_create` | 422 | starting or adopting a series without the right to create a task beside the template (`params`: `series`) |
| `tasks.series_needs_person` | 422 | a drone account starts or adopts a series (`params`: `series`) |
| `tasks.not_a_template` | 422 | `adoptSeries` on a task without a rule, or on an occurrence |
| `tasks.adopt_needs_write` | 404 | `adoptSeries` without write on the template |
| `tasks.unknown_operation` | 404 | no operation of that name (`params`: `op`) |
| `tasks.end_ambiguous` | 409 | a reference end that holds at most one object (`parent`, `series`, `current` of a task, `taskRoomOf` of a tray's room) shows more than one while the module reads it (`params`: `id`, `end`); see [Ends that hold at most one object](#ends-that-hold-at-most-one-object) |
| `tasks.internal` | 400 | the kernel answered without an expected id |
