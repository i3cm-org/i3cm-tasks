# Design decisions

Decisions that shape the `tasks` module, in the format of MADR (Markdown Architectural Decision
Records). Each record states its context, the decision, the alternatives considered and the
consequences. A record is never rewritten in substance: a later decision supersedes it and the old
record points to its successor. Decisions of the kernel that the module follows (rights from profiles,
generators, signed packages and others) are recorded in the kernel's
[decisions](https://github.com/i3cm-org/i3cm-base/blob/main/docs/decisions/README.md) and not repeated
here.

New records start from [the template](0000-template.md).

| Record | Decision | Status |
|---|---|---|
| [0001](0001-one-task-type.md) | To-dos and tasks are one type; projects, checklists and series are structure | accepted |
| [0002](0002-deadlines-as-a-facet.md) | Weighted deadlines are a facet of the task, with the task's due date | accepted |
| [0003](0003-overdue-is-derived.md) | Dates are separate attributes, and "overdue" is derived, not a status | accepted |
| [0004](0004-completion-on-every-path.md) | Completing works on every path, through an operation and a hook | accepted |
| [0005](0005-series-advance-on-completion.md) | A series advances when its current task is done, by a rule only on its template | accepted |
| [0006](0006-series-run-as-their-owner.md) | Each series runs as a generator in the identity of its owner | accepted |
| [0007](0007-escalation-model.md) | Escalation marks a task once and adds its targets to the assignees | accepted |
| [0008](0008-access-from-data-conditions.md) | Assignees and escalation targets reach their tasks through conditions on the task | superseded by [0012](0012-interim-version-without-placement-rules.md) |
| [0009](0009-calendar-through-the-public-api.md) | The calendar is browser code that reads through the public API with the caller's token | accepted |
| [0010](0010-assignee-access-through-trays.md) | Assignee access through rooms per account or group instead of conditions | accepted; refined by [0016](0016-trays-as-room-kinds-with-seats.md) |
| [0011](0011-escalation-and-series-under-rooms.md) | Escalation counts a cost budget and skips what it may not write; the next occurrence chooses a room | accepted (planned, in progress) |
| [0012](0012-interim-version-without-placement-rules.md) | An interim version loads on the kernel 0.12 before placement rules exist; assigning gives no access in it | superseded by [0016](0016-trays-as-room-kinds-with-seats.md) |
| [0013](0013-next-occurrence-in-the-same-rooms.md) | The next occurrence of a series is created in the same rooms and under the same parent | accepted (planned) |
| [0014](0014-cancelled-and-due-on-a-day.md) | A cancelled task is closed like a done one; a task is due at a time or on a day | accepted |
| [0015](0015-closed-trees-freeze-and-templates-dissolve.md) | Closed trees of tasks are frozen after 30 days; deleting a template dissolves its series | accepted |
| [0016](0016-trays-as-room-kinds-with-seats.md) | Trays are room kinds with seats filled by the module; absences seat a deputy | accepted |
