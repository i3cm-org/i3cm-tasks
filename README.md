# i3cm-tasks

The tasks module of i3cm, namespace `tasks:`. It ships with the i3cm base and is
activated in every tenant, so other modules may depend on it.

It provides one task type for to-dos and tasks alike, with responsibility, status
and subtasks; due dates on every task, and weighted deadlines as a facet of the same
task; and views such as "my tasks", "due and overdue", the deadline book and
resubmissions.

This repository holds the declarative part of the module (types, views, texts).
Work in progress; nothing here is released yet.

## Layout

- `i3cm/module.ts` — module manifest
- `i3cm/types/` — types
- `i3cm/aspects/` — aspects
- `i3cm/i18n/{de,en}.ftl` — texts
- `i3cm/ui/<namespace>.html` — UI templates

## License

Apache-2.0, see [LICENSE](LICENSE).

## Checking

From a checkout of the i3cm base (`i3cm-org/i3cm-base`):

```sh
node tools/typecat/typecat.mjs types --module /path/to/i3cm-tasks --out /tmp/catalog.json
```
