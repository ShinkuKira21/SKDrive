# Queue

**Status:** Proposed. The open questions below need answers before it can be built.

## The problem

In GNOME Files, a moved file does not exist at its new place until the move ends, so nothing
can be done with it there. A terminal can do it:

```bash
mv A x/ && mv x/A x/B && cp -r x/B y/
```

SKDrive should let people queue the same steps in advance.

## How it would work

- There are two views: what is on the drive now, and the planned view, which is the drive
  plus every queued step.
- A step can use a file that only exists in the planned view.
- The queue is saved to disk and resumes after a crash or forced shutdown.
- One job runs at a time per hard disk. Steps that don't depend on each other can run
  together on different drives.
- If a step fails, only the steps that depend on it pause.
- Steps can be reordered, paused and undone where that is possible. Each shows its matching
  command.

## Open questions

- What to do when another program changes a file that is in the queue. Every step needs a
  fresh check just before it runs.
- Which steps can be undone, and for how long.
- Whether a move then a rename should be merged into one step.
- How moves into Google Drive wait for the upload without blocking the rest of the queue.

Source: CJB knowledge `82276db4-e968-48d3-ad35-f20c37b1af15`, revision 1.

---

*Last updated: 25 December 2026. Author(s): ShinkuKira21.*
*This document is a design.*
