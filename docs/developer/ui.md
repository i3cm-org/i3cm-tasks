# UI: views, templates, calendar

The module's UI is declarative except for one component: views in `i3cm/aspects/tasks.ts`,
snippet templates and the calendar page in `i3cm/ui/tasks.html`, texts in `i3cm/i18n/`, and the
browser code of `<tasks-calendar>` in `i3cm/ui/*.ts`. How the frame uses these is in the kernel's
[browser UI guide](https://github.com/i3cm-org/i3cm-base/blob/main/docs/developer/ui.md) and
[views](https://github.com/i3cm-org/i3cm-base/blob/main/docs/developer/types.md#aspects-views).

## Views

Each view (aspect) has an entry type, a filter (`where`) and a grouping (`groupBy`). "Open" means
`status != 'done' and status != 'cancelled'`. Groups by day use `due.toString().substring(0, 10)`
(the date part of the stored timestamp), by month `substring(0, 7)`. A task due on a day carries
`dueDate` and no `due`: the views by due date find it by its day (`upcoming` from today to seven
days from today, `overdue` from the next day on), but group it under "—" (no value) until the
kernel can group by either of two attributes.

| Aspect | Entry type | Shows | Grouped by |
|---|---|---|---|
| `mine` | `tasks:Task` | open tasks with `assignees = %me` (the account or one of its groups) | status |
| `due` | `tasks:Task` | open tasks with a due date or due day | due day |
| `upcoming` | `tasks:Task` | open tasks due from now (due on a day: from today) through the seventh day from today | due day |
| `overdue` | `tasks:Task` | open tasks with `due < now()`, or `dueDate < today()` for those due on a day | due day |
| `deadlines` | `tasks:Deadline` | open weighted deadlines (the deadline book) | month of `due` |
| `deadlineReminders` | `tasks:Deadline` | open deadlines with `reminderAt <= now()` | reminder day |
| `resubmissions` | `tasks:Task` | open tasks with `deferredTo` | `deferredTo` day |
| `followUps` | `tasks:Task` | tasks with status `waiting` and `followUpAt` | `followUpAt` day |
| `open` | `tasks:Task` | every task that is not closed (neither done nor cancelled) | status |
| `roles` | `tasks:Task` | open tasks with a `role` (attached by other modules) | `role` |
| `projects` | `tasks:Task` | top-level tasks with subtasks (any status) | status |
| `escalated` | `tasks:Task` | open tasks with `tasks:Escalation` or (from an earlier version) `escalatedAt` | none (a group by due day would leave out tasks due on a day) |
| `escalatedToMe` | `tasks:Task` | open tasks with `escalateTo = %me` (before and after escalation) | due day |

Every view shows only what the caller may read; the filter narrows, it grants nothing.

**Nodes.** Task views share one node definition (`taskNode`): attributes `subject`, `status`,
`due`, `dueDate`, `deferredTo`, `followUpAt`, `plannedAt`, `waitingFor`, `escalatedAt`, `role` and `subtaskCount`
(`subtasks.count()`); sub-nodes `subtasks` as a folder that accepts dropped tasks
(`dropType: "tasks:Task"`); tabs `subtasks` (columns subject, status, due), `assignees`,
`concerns` and `escalateTo`. The deadline views use `deadlineNode`: attributes `subject`, `due`, `dueDate`,
`direction`, `reminderAt`, `status`, `basis`, `escalatedAt`; tabs `assignees`, `concerns`,
`escalateTo`; no sub-nodes.

## Snippet templates

`i3cm/ui/tasks.html` holds one `<template data-aspect="…" data-type="…">` per view and entry type,
shown above the tabs of a node. They contain no code:

- task views (`mine`, `due`, `upcoming`, `overdue`, `resubmissions`, `followUps`, `open`, `projects`):
  status, due date, number of subtasks; `escalated` adds `escalatedAt` of an earlier version, `roles` the role. A node path names only
  attributes of the node's type, its supertypes and its host: the attributes of `tasks:Escalation`,
  an attachable facet, cannot be shown in a node, only filtered on;
- deadline views (`deadlines`, `deadlineReminders`): due date, direction, reminder date;
- every snippet ends with `<base-action op="tasks/complete" params='{"id": "{id}"}'>`, the "Done"
  button, which calls [`complete`](operations.md#complete).

`escalatedToMe` has no snippet template on `main`; its nodes show the frame's default details.

## Icons

`i3cm/ui/icons/` holds the icon of the work page and the icons of the default view of `tasks:Task` (see
[types](types.md#taskstask)): plain vector SVG in `currentColor`, checked by the kernel's `typecat`
against its allowlist. `task.svg` is an empty box, `task-waiting.svg` a box with a clock,
`task-done.svg` a box with a check mark, `task-cancelled.svg` a crossed box.

`tasks.svg` is the icon of the work page `main` (a checklist: two ticked rows and an empty box),
declared in `module.ts` (`pages`) and shown by the frame before the page's title.
The kernel's `typecat` refuses a `work` page without an icon (`page.no_icon`) and an icon that is
no checked file of `i3cm/ui/icons/` (`icon.missing`); `GET /v1/ui/pages` gives it as the address
the file is served at.

## Calendar

The work page `main` is declared in `module.ts`:
`{ name: "main", level: "work", title: "Task calendar", titleKey: "tasks-page-main", icon: "tasks.svg" }`.
Its body is the template without `data-name`
(`<template data-page="tasks" data-title="Task calendar" data-title-key="tasks-page-main">`), which
is the page `main` (address `#p=tasks`); it contains the styles and one `<tasks-calendar>`. The
page has no `requires`: the kernel lists it for everyone who sees the module (since 0.8.0-alpha.8;
before, as an undeclared tool page, for every signed-in account).

| File | Role |
|---|---|
| `i3cm/ui/tasks.ts` | Entry the frame imports (`modules/tasks/tasks.js`): defines `tasks-calendar` |
| `i3cm/ui/calendar.ts` | `CalendarElement` (extends `I3cmElement` of `@i3cm/ui`): toolbar, legend, grid; `objectAddress(id)` |
| `i3cm/ui/calendar-model.ts` | Data without DOM: date ranges, loading, grouping by day |

**What it shows.** A month (whole weeks) or a week, Monday to Sunday, in the browser's time zone.
`view="week"` on the element starts with the week. Kinds of entries:

| Kind | Source | Notes |
|---|---|---|
| `deadline` | `tasks:Task.due` or `dueDate` of a task with the deadline facet | coloured by direction |
| `reminder` | `tasks:Deadline.reminderAt` | coloured by direction |
| `due` | `tasks:Task.due` or `dueDate` of other tasks | `dueDate`: on its day, without a time |
| `planned` | `tasks:Task.plannedAt` | appointment |
| `resubmission` | `tasks:Task.deferredTo` | |
| `followUp` | `tasks:Task.followUpAt` | |

Each kind can be hidden in the legend; closed tasks (done or cancelled) are hidden unless "Show done
tasks" is ticked, and then shown as closed alike. `dueDate` is read as a source of its own, by the local
days of the shown range. Within a day, entries without a time come first. An entry shows its local time (unless midnight, or for a due date or deadline on a
day, which stands on its `dueDate` without a time) and its subject, and links to the object in the
built-in view `_id` (`#a=_id&n=o:<id>`).

**How it reads.** Only through the frame's `api`, with the caller's token, so it shows what the
caller may read:

1. per source one list request
   `GET /v1/types/{type}/objects?attr=<attr>&from=<start>&to=<end>&limit=1000`, range in UTC,
   continued with `after` up to 5 pages (`PAGE`, `MAX_PAGES`); more sets a note that the range is
   incomplete;
2. subject, status and facets of all found ids with `POST /v1/objects/batch`, 200 ids per request
   (`BATCH`); objects that cannot be read are left out;
3. entries sorted by time, kind, subject. A newer refresh wins over an older one still running.
   Errors are shown with the server's `hint`.

## Texts

`i3cm/i18n/en.ftl` and `de.ftl` carry the same keys (keep them so):

| Keys | For |
|---|---|
| `tasks-Task-name`, `tasks-Task-description`, `tasks-Deadline-name`, `tasks-Deadline-description` | types |
| `tasks-Task-status-<value>`, `tasks-Deadline-direction-<value>` | enum values |
| `tasks-<aspect>--label-_name` | name of a view |
| `tasks-<aspect>--label-<key>` | labels of node attributes, tabs, folders and the `data-label` keys of the snippets (`doneAction`), per view |
| `tasks-<aspect>--label-_none` | group of nodes without a value |
| `tasks-calendar-*` | the calendar: toolbar, loading and truncation notes, `tasks-calendar-kind-<kind>` |
| `tasks-page-main` | title of the work page `main` (the task calendar) |

Labels are per view, so every view repeats the full set of keys its node uses; a new attribute,
tab or `data-label` in a node needs its key in every view that uses that node, in both files. The
page title comes from `tasks-page-main` ("Task calendar", "Aufgabenkalender"), the `titleKey` of
the declared page; `title` is the fallback.

## Tests

`test/ui/` tests the browser code with Node's test runner, without a browser:

| File | Tests |
|---|---|
| `calendar.test.mjs` | `calendar-model.ts`: ranges across months and daylight saving time, list and batch requests, deadline detection, local day of late UTC dates, hiding done and cancelled tasks, tasks due on a day (read from `dueDate` by day, no time, first in their day), paging and truncation, grouping, stamps |
| `calendar-element.test.mjs` | `<tasks-calendar>` with the frame's minimal DOM (`installDom`, `settle` from the frame's `lib/testing.js`) and a fake `api`: month grid and links, error with hint, object address |
| `frame-hook.mjs`, `frame-resolve.mjs` | resolve `@i3cm/ui` to the frame's `lib/i3cm-ui.js` from `I3CM_FRAME_UI` |

Run from the repository with Node.js 22; `I3CM_FRAME_UI` points to the frame's `ui/` directory of
a kernel checkout (without it the component tests are skipped). The tests expect the time zone
`Europe/Berlin`:

```sh
I3CM_FRAME_UI=$KERNEL/ui TZ=Europe/Berlin \
  node --experimental-strip-types --import ./test/ui/frame-hook.mjs --test test/ui/*.test.mjs
```

Types, views, texts and templates are checked by the kernel's `typecat check` (see the
[README](../../README.md#checking)).
