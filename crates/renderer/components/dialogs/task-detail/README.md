# The window of a task

- `window` has the window itself: its header, its tabs, its edit form, its git menu, and what it shows of a finished task.
- `changes` is the Changes panel, with the diff of a file and the comparison of two pictures.
- `changes-list` has the parts around a diff: the changed files, the commit graph and the sections beside it.

Begin with `window/src/task_detail_body.rs`. What a user sees in it is in [Task detail](../../../../../docs/user-guide/task-detail.md).
