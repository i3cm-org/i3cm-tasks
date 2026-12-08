# 0013 — The next occurrence of a series is created in the same rooms and under the same parent

- Status: accepted (planned; waits for the kernel)
- Date: 2026-12-07

Supersedes the room choice in [0010](0010-assignee-access-through-trays.md) (d) and
[0011](0011-escalation-and-series-under-rooms.md) item 4. Until the kernel offers what this record
relies on, 0.6.0 follows [0012](0012-interim-version-without-placement-rules.md) item 6.

## Context

Under the kernel 0.12 a task lies in several rooms, some of them placed by rules (the trays of its
assignees) or inherited from its parent task. The next occurrence of a series must lie where the
completed one lies as an ordinary task, not in a tray room, and under the same parent. The acting
identity often reads none of these rooms, and may not read the parent task; a room or a parent it may
not read must not be revealed to it, also not by the module acting on its own account.

## Decision

1. The module asks the kernel whether the acting identity may create a task beside the completed
   occurrence. If yes, it creates the successor with the kernel's help "in the same ordinary rooms"
   and "under the same parent" as the completed occurrence; the kernel checks the rights of the
   acting identity in each room and on the parent without naming either. The module chooses no room
   and reads no parent.
2. If the answer is no, no order is tried: completing leaves the successor pending, and the
   generator's run succeeds with the reason, so the generator stays active and creates the
   successor once the rights fit. The successor is never created elsewhere or without
   its parent for that reason.
3. If the completed occurrence lies in no ordinary room any more (only in trays or through its
   parent), the successor is created in the module room `tasks`, under the same parent.

## Alternatives considered

- **The module chooses a room from the origin of each placement** (the earlier design): it needs the
  rooms of the occurrence, which the acting identity may not read.
- **The module reads the rooms on its own account:** it would reveal rooms the identity may not read.
- **Creating the successor without its parent when the parent is out of reach:** it changes the
  structure silently.

## Consequences

The successor lies in all ordinary rooms of the completed occurrence, not in one. The module neither
reads nor names rooms or parents for this. Series advanced under 0.6.0 whose successors moved to
`tasks` stay there; the planned behaviour takes the rooms of the current occurrence as they are.
