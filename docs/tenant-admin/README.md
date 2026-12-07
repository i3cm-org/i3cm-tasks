# Tenant administration: the `tasks` module

This page covers setting up the `tasks` module in a tenant: the profiles it brings, how to give people
access, deadlines and escalation, series, and what users see. Groups, profile assignments, invitations,
the tenant's time zone and rights in general are described in the kernel's
[tenant administration guide](https://github.com/i3cm-org/i3cm-base/blob/main/docs/tenant-admin/) and its
page on [profiles and rights](https://github.com/i3cm-org/i3cm-base/blob/main/docs/tenant-admin/profiles-and-rights.md).
The types and their attributes are described in [../developer/types.md](../developer/types.md), the
operations in [../developer/operations.md](../developer/operations.md).

## The module in a tenant

`tasks` is a mandatory module: it is active from the tenant's creation and cannot be deactivated.
There is nothing to activate. It brings the room `tasks` (below the root room), its profiles and its
account `tasks:system`, which escalates overdue tasks. `GET /v1/modules` shows it with
`mandatory: true`.

Nobody can work with tasks until you give them a profile of the module.

## Profiles

| Profile | Grants | Give it to |
|---|---|---|
| `tasks:reader` | read on all tasks and deadlines in the tenant | people who must see all tasks without changing them (controlling, auditors) |
| `tasks:worker` | everything of `tasks:reader`, and write, create, delete, place and remove on all tasks and deadlines | people who create, assign and manage tasks for others (team leads, dispatchers, the office) |
| `tasks:assignee` | read and write on the tasks the account, or one of its groups, is assigned to (`assignees`) | everyone who receives tasks |
| `tasks:escalation` | read on the tasks that name the account, or one of its groups, as escalation target (`escalateTo`) | everyone who may be named as escalation target (supervisors) |
| `tasks:system` | what `tasks:worker` may, and read on accounts and groups (`base:Carrier`) | nobody: it belongs to the module's account |

All rights apply from the root room down, so they cover tasks in every room. `tasks:assignee` and
`tasks:escalation` carry a condition: the data (who is assigned, who is named as target) decides which
tasks they reach, the profile only decides whether that counts at all. It is therefore safe to give
them to a large group, such as all staff.

**Workers also need to read accounts and groups.** Assigning a task, or naming an escalation target,
links the task to an account or group, and linking needs read on the other end. Give workers
`base:reader` as well, or another profile with read on `base:Carrier`. Without it, assigning fails as
if the account did not exist.

**What assignees may do.** An assignee may change everything on the task, including its assignees: they
may hand it on to others or add colleagues. If they remove themselves (and none of their groups stays
assigned), they lose access to the task in the same step. They may not create tasks of their own unless
they also have `tasks:worker`; to give everyone a personal to-do list, give `tasks:worker` to those who
need it.

## Giving people access

Profiles are given to groups or accounts with `POST /v1/assignments` (it needs the right to grant
rights). A typical tenant:

```sh
# everyone receives tasks and may be named as escalation target
curl -X POST -H "Authorization: Bearer $TOKEN" -H "Content-Type: application/json" \
     -d '{"profile": "tasks:assignee", "carrier": "<group of all staff>"}' $SERVER/v1/assignments
curl -X POST -H "Authorization: Bearer $TOKEN" -H "Content-Type: application/json" \
     -d '{"profile": "tasks:escalation", "carrier": "<group of all staff>"}' $SERVER/v1/assignments
# team leads create and assign tasks
curl -X POST -H "Authorization: Bearer $TOKEN" -H "Content-Type: application/json" \
     -d '{"profile": "tasks:worker", "carrier": "<group of team leads>"}' $SERVER/v1/assignments
curl -X POST -H "Authorization: Bearer $TOKEN" -H "Content-Type: application/json" \
     -d '{"profile": "base:reader", "carrier": "<group of team leads>"}' $SERVER/v1/assignments
```

Tasks can be assigned to accounts or to groups: a task assigned to a group shows under "My tasks" of
every member, and every member may work on it. Agents get an agent account with the same profiles as a
person in their place, and a token (see the kernel's guide, "Tokens for agents").

## Deadlines and escalation

**Due dates and deadlines.** Every task may have a due date (`due`). A task becomes a **deadline** by
carrying the facet `tasks:Deadline` in addition: its date is still the task's `due`, and the facet adds
the direction (`against_us`: we must act in time; `for_us`: the other side must), an advance reminder
date (`reminderAt`), what happens when it passes (`effect`) and its legal or contractual basis (`basis`).
Deadlines appear in the deadline book and the calendar; a deadline is completed like any task.

**Escalation.** Once an hour the module's account escalates every open task whose `escalatedAt` is
empty and that is

- a deadline against us whose advance reminder date has come (without one: whose due date has passed),
- or a task without a deadline whose due date has passed.

Deadlines for us are never escalated. Escalating sets `escalatedAt` and adds the task's escalation
targets (`escalateTo`) to its assignees, so the task shows under their "My tasks"; a task without
targets is only marked. A task is escalated once; emptying `escalatedAt` arms it again.

To set this up:

1. Give the people who may be named as targets `tasks:escalation` (and `tasks:assignee`, so that they can
   work on a task once it is escalated to them). With `tasks:escalation` they see the task in the view
   "Escalated to me" before the escalation already.
2. Let workers fill in `escalateTo` (and, for deadlines, `reminderAt`) when they create tasks. Groups are
   good targets: "the team leads of accounting" stays right when people change.
3. Set the tenant's time zone (`PUT /v1/tenant/time-zone`), so that "today" in the views is your
   calendar day.

An example order that creates a deadline against us with an advance reminder, assigns it and names an
escalation target (room: the module room `tasks`, its id from `GET /v1/rooms`):

```json
{"ops": [
  {"op": "create", "ref": "t", "room": "<tasks room id>", "types": {
    "tasks:Task": {"subject": "Appeal against the tax assessment", "status": "open", "due": "2027-01-15T23:59:00Z"},
    "tasks:Deadline": {"direction": "against_us", "reminderAt": "2027-01-08T08:00:00Z", "basis": "tax code"}}},
  {"op": "link", "reference": "tasks:Task.assignees", "from": "t", "to": "<account or group id>"},
  {"op": "link", "reference": "tasks:Task.escalateTo", "from": "t", "to": "<supervisor group id>"}
]}
```

## Series

A series is a task with a recurrence rule (`recurrence`, e.g. `FREQ=MONTHLY;BYMONTHDAY=-1`). The next
occurrence is created when the current one is done, dated by the rule after the completed task's due
date. The supported rules are listed under [supported rules](../developer/operations.md#supported-rules).

- **Who may start a series.** Whoever sets the rule owns the series. They need the right to create
  tasks without a condition (in practice `tasks:worker`); an assignee cannot start one
  (`tasks.series_needs_create`). Drone accounts cannot own series (`tasks.series_needs_person`).
- **With whose rights it runs.** Each series has a generator of the module (`series:<template id>`) that
  runs hourly in the owner's identity, with the owner's rights at the time. Assignees complete
  occurrences as usual; the next one is created by the owner's generator.
- **When the owner leaves.** If the owner is deactivated or deleted, or loses the right to create
  tasks, the generator rests, and you see a notice under `GET /v1/generators/notices`. Resuming it does
  not help. Let someone who may write the template and create tasks take the series over:
  `POST /v1/modules/tasks/ops/adoptSeries` with `{"id": "<template>"}`. Their generator replaces the old
  one, and an occurrence already done is followed up.
- **Ending a series.** Empty the rule on the template or delete the template; an `UNTIL` or `COUNT` in
  the rule ends it as well.

## What users see

- **Views** (in the navigation of the web interface; also through the API and the file system):
  "My tasks", "Due and overdue", "Due within 7 days", "Overdue", "Deadline book",
  "Deadline reminders", "Resubmissions", "Follow-ups", "Projects" (tasks with subtasks), "Escalated" and
  "Escalated to me". Every view shows only what the user may read; done tasks are left out, except in Projects.
- **A "Done" button** on every task. Completing records when the task was done; setting the status back
  clears it.
- **The page "Calendar"** (button in the header): due dates, deadlines with their direction, advance
  reminders, appointments, resubmissions and follow-ups by month or week, in the browser's time zone.
  It shows what the user may read, like the views.
- **Subtasks** below every task: a project is a task with subtasks, a checklist is the ordered list of a
  task's subtasks. Subtasks live and are deleted with their task.

What the screens look like and how module authors extend them is in [../developer/ui.md](../developer/ui.md).

## Planned (in progress)

For the version of the module for the kernel 0.12 the profiles `tasks:assignee` and `tasks:escalation`
lose their conditions, which the kernel then no longer accepts. The decided design: the module keeps
two rooms per account or group that receives tasks or is named as escalation target (in the module
room `tasks-trays`), assigns these profiles there by itself and lets the kernel place assigned tasks in
those rooms. For tenant administrators this means:

- You no longer assign `tasks:assignee` and `tasks:escalation` yourself.
- Anyone who may write a task can give any account or group — people, groups, agent and service
  accounts — read and write on it and its subtasks by assigning it, but only rights they hold
  themselves.
- Workers no longer move tasks between rooms by hand, and there is no operation for it. A subtask is
  hung under its parent when it is created; moving it under another parent later is not offered for
  now.
- Rights on a task, including delete and freeze, reach its subtasks.
- Deleting an account or group that holds trays is not blocked by them.

This is not part of the current releases; see decision
[0010](../decisions/0010-assignee-access-through-trays.md).
