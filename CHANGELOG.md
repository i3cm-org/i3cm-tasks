# Changelog

Notable changes per version of the `tasks` module, newest first. i3cm is not stable before 1.0;
read the entry of every version you skip.

## 0.6.0 — interim version for the kernel 0.12 (unreleased)

0.6.0 loads on the kernel 0.12, which refuses rights with conditions. It is an interim version:
**assigning a task or naming an escalation target gives nobody access to it yet.** It is meant for
test instances and demonstrations, not for tenants whose people work on their tasks only through
`tasks:assignee` or `tasks:escalation`. The CI builds and checks it against kernel tag `v0.12.0`.

### Before you install

- List the profile assignments (`GET /v1/assignments`) and end every assignment of
  `tasks:assignee` or `tasks:escalation` that was made **at a room** rather than in the root room:
  under 0.6.0 such an assignment gives every task in that room and below it.
- Do not assign profiles at the module room `tasks` while 0.6.0 is installed (see series below).

### Access and profiles

- No profile carries a condition, a minus right or `selfService` any more.
- `tasks:assignee` and `tasks:escalation` act only in the new module room `tasks-trays`, where this
  version places nothing. Accounts that hold only one of them lose access to their tasks;
  accounts with `tasks:reader` and `tasks:assignee` still read all tasks but no longer write the
  ones assigned to them.
- `tasks:worker` no longer places or removes tasks. There is no operation to move a task into
  another room or under another parent; a subtask is hung under its parent in the order that
  creates it, which needs write on the parent.
- On the kernel 0.12 the rights on a task reach its subtasks, also in rooms where the person has no
  rights (a limit of four levels is planned in the kernel).
- A tenant administrator can give access by hand: a room, the tasks placed in it, and
  `tasks:assignee` assigned at that room.
- New module room `tasks-trays`, created by the module sync also in tenants where the module is
  already active. The module declares its colour (`color`), which the current kernel ignores.

### Operations

- `onDone` is marked `hookOnly`: only its hook runs it; direct calls are refused with
  `module.hook_only`. Complete a task with `complete` or by setting `status` to `done`.
- No operation acts as the module's account, and none is a data source.

### Series: the room of the next occurrence

- The next occurrence is created in a room of the completed one that the acting identity reads
  and may create tasks in; otherwise in the module room `tasks`, if it may create a task beside
  the completed one; otherwise it stays pending (`"pending": true`) and the generator reports
  `tasks.no_room` every hour. The module reads no rooms on its own account.
- Known gaps until the kernel can create an object in the same rooms and under the same parent as
  another: successors of identities that read no rooms (an ordinary worker) move to `tasks` and
  stay there in later versions; completing fails with `rights.denied` for someone who may create
  only in single rooms they do not read; an occurrence in several rooms gets a successor in one;
  a room the occurrence has only through its parent may be chosen; a parent task the identity
  cannot read is left out of the successor.
- A parent task the identity may read but not write leaves the successor pending
  (`"reason": "parent_not_writable"`; `advance` answers `tasks.parent_not_writable`, 422). The
  parent is never dropped for that reason.

### Frozen tasks

- Escalation leaves frozen tasks out (`_frozen = false` in its filters): they are neither
  escalated nor named. A task frozen during a run is skipped with the reason `frozen`.
- Escalation counts a cost budget per run, looks at no more than 2,000 candidates and answers
  `{"escalated", "skipped", "truncated"}`.
- A series ends, with `"seriesEnded": true, "frozen": true`, when its template or the parent task of
  its current occurrence is frozen; a done occurrence that is not frozen gets `advancedAt`. A frozen
  completed occurrence still gets its successor, without the mark.

### For developers

- New errors: `tasks.no_room` (422), `tasks.parent_not_writable` (422).
- The type `tasks:Tray` and the code for trays, migration and repair are in the repository but
  not declared or dispatched; they belong to the next version.
- `test/module.test.mjs` checks the module declaration; the CI runs it.

## 0.5.0

Tasks, deadlines as a facet, eleven views, the calendar page, series from recurrence rules and
hourly escalation, built for the kernel 0.11 line.
