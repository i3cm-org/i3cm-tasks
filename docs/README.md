# Documentation

The `tasks` module (namespace `tasks:`) brings tasks, deadlines and views of them to i3cm. It is
a mandatory module: it ships with the i3cm base, is active in every tenant from its creation, and
other modules may depend on it (`import { Task } from "@i3cm/tasks"`).

In one paragraph: one type `tasks:Task` serves for to-dos and tasks alike, with assignees, status,
dates and subtasks; a weighted deadline is the facet `tasks:Deadline` on the same object; thirteen
views list tasks by what matters now (mine, due, overdue, deadline book, resubmissions, ...); a
calendar page shows all dates; tasks with a recurrence rule produce their next occurrence when the
current one is done or cancelled; overdue tasks are escalated every hour. The module's code is a WebAssembly
component in `ops/`.

| You want to | Read |
|---|---|
| Understand how the module is built and meets the kernel | [architecture.md](architecture.md), then [decisions/](decisions/README.md) for why |
| Know every type, attribute, reference end and filter | [developer/types.md](developer/types.md) |
| Call an operation, or know what the hooks and the schedule do | [developer/operations.md](developer/operations.md) |
| Change templates, views, texts or the calendar | [developer/ui.md](developer/ui.md) |
| Install or update the module on an instance | [operator/README.md](operator/README.md) |
| Give people rights on tasks in a tenant | [tenant-admin/README.md](tenant-admin/README.md) |

The kernel's documentation explains the concepts these pages build on:
[architecture](https://github.com/i3cm-org/i3cm-base/blob/main/docs/architecture.md),
[type notation and views](https://github.com/i3cm-org/i3cm-base/blob/main/docs/developer/types.md),
[module repos and WebAssembly code](https://github.com/i3cm-org/i3cm-base/blob/main/docs/developer/modules.md),
[browser UI](https://github.com/i3cm-org/i3cm-base/blob/main/docs/developer/ui.md) and the
[REST API](https://github.com/i3cm-org/i3cm-base/blob/main/docs/developer/api.md).

## State

These pages describe module version 0.9.0-alpha.3, a pre-release for kernel
0.13.0-beta.7 or later (features `clone`, `blockers`, `weak-references`, `room-kinds`, `seats`,
`folders` and `object-protected-by`; see the [CHANGELOG](../CHANGELOG.md)). Since 0.7.0 other
modules attach tasks to their objects ([Tasks from other modules](developer/types.md#tasks-from-other-modules)),
with the status `cancelled` and tasks due on a day (`dueDate`); 0.8.0 adds frozen tasks, the
marker `tasks:Open`, escalation records and cloning. 0.9.0 brings the trays: the kernel places
tasks in rooms per assignee and escalation target, so assigning a task gives access again, and
absences seat a deputy ([tenant-admin](tenant-admin/README.md#trays-and-absences),
[decision 0016](decisions/0016-trays-as-room-kinds-with-seats.md));
[architecture.md](architecture.md#trays-since-090-alpha1) summarises it.
