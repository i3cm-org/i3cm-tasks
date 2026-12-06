# 0010 — Assignee access through rooms per account or group instead of conditions (planned)

- Status: proposed
- Date: 2026-12-06

Planned (in progress) for the kernel 0.12 line; not part of the current releases. Several points are
still open; they are listed under [Open questions](#open-questions).

## Context

The kernel 0.12 no longer accepts rights with conditions in module packages and replaces them with
rooms and placement rules: an object may lie in several rooms, and a rule declared by a module places
it in rooms derived from its data. The profiles `tasks:assignee` and `tasks:escalation`
([0008](0008-access-from-data-conditions.md)) depend on conditions and must be rebuilt.

## Decision

1. Design proposed: a new facet `tasks:Tray` on accounts and groups names two rooms the module keeps
   for that holder: one for tasks assigned to it, one for tasks it may be escalated to. The facet
   carries one attribute, `traySince`, used to find holders. The rooms lie in a module room of their
   own, `tasks-trays`, below the root room, not below the room `tasks`, so that rights given at
   `tasks` do not reach them.
2. Two placement rules put a task into the task room of each assignee and the watch room of each
   escalation target. Removing an assignee removes exactly that placement.
3. The module's account creates a holder's tray at its first assignment and assigns `tasks:assignee` and
   `tasks:escalation` at those two rooms; the profiles lose their conditions. Only the module's account
   writes trays. Proposed: a hook on linking `assignees` and `escalateTo` sets the tray up.
4. Workers lose the rights to place and remove tasks; an operation `setParent` moves a task below
   another one with the checks this needs.
5. Proposed: a lifecycle hook migrates existing assigned tasks in bounded steps, and a daily repair
   schedule removes rooms of holders that no longer exist. Which hook runs on upgrade and how many
   placements one step may write are still being measured; the limits are provisional.
6. Escalation and series are adapted to objects in several rooms and to frozen objects; see
   [0011](0011-escalation-and-series-under-rooms.md).

## Alternatives considered

- **Keeping conditions:** not possible; such a package is refused by the kernel 0.12.
- **Trays as objects of their own pointing to the holder:** a placement rule needs the room reference on
  the object it reaches through `assignees`, which is the holder itself.
- **Trays below the room `tasks` or in a parking room:** rights and blocks at `tasks` would reach all
  assigned tasks; placing across a parking boundary is not allowed.

## Open questions

- **(a) Who may grant access by assigning.** Under this design anyone who may write a task can give an
  account or group read and write on it, and on its subtasks, by assigning it. Whether that is
  acceptable or must be restricted is open; today only a profile assigned by an administrator grants
  this.
- **(b) Frozen tasks.** Three ways are on the table: frozen tasks are skipped by escalation, and a series
  whose template or parent is frozen ends; or tasks cannot be frozen at all; or freezing is limited by a
  hook to completed tasks whose subtasks are completed, advancing the series first.
- **(c) Moving tasks between rooms.** Whether editors need an operation to move tasks to other rooms
  once workers lose `place` and `remove`, and whether making a task a subtask (`setParent`) must
  require the right to delete the task, since rights to delete and freeze the parent then reach it.
  Hanging a task under another one would also pass `derive` and `history`; the operation can only check
  `delete`.
- **(d) Room of the next occurrence.** The proposal: tray rooms are excluded; otherwise the first
  remaining room of the completed task; otherwise the module room `tasks`, if the acting identity may
  create there; otherwise there is no room, and `complete`, `onDone` and `adoptSeries` leave the next
  occurrence pending while `advance` answers with an error. This waits for an answer from the kernel.
- **(e) Deleting an account or group that holds trays.** Whether the kernel ends the tray links without
  extra rights is open. Until it is decided, deleting such an account or group may be blocked.
- **(f) Rights passed to subtasks.** Whether rights to delete and freeze pass to subtasks through parts
  is open with the owner. Separately, the depth limit of four levels for rights passed to parts waits
  for the kernel's confirmation.
- **(g) Series templates.** Either the template of a series is its first real task and stays under the
  root room, or templates of generators must lie outside the data room. The second reading would mean
  a separate template in a parking room.

## Consequences

Access would no longer depend only on profiles assigned by an administrator: anyone who may write a
task would be able to grant access by assigning (open question a). Placements are data the kernel can
index and audit. Tenant administrators would no longer assign the two profiles themselves. The
module's account gains rights on rooms and assignments in its own module room. Escalation and series
change: a cost budget per run with skipped and truncated results, a room choice for the next
occurrence, and handling of frozen tasks ([0011](0011-escalation-and-series-under-rooms.md)).
Upgrading needs the migration to finish before the new access applies to existing tasks.
