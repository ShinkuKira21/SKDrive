# Upload status

**Status:** Proposed. Reading a file's state comes from checked records. Live progress has
not been checked.

## What it shows

| State | Meaning | Safe to delete the original? |
| --- | --- | --- |
| Waiting | Only on this PC | No |
| Uploading | On its way, with percentage and time left when they are known | No |
| On Google | rclone recorded a finished upload | Yes |
| Unknown | The record is missing, unreadable or unclear | No |

A notification says when an upload has finished and the original is safe to delete.

## Reading a file's state

A mounted Google Drive folder writes to rclone's buffer first. Each buffered file has a JSON
record under `<buffer>/vfsMeta/<remote>/<path>`. The fields used are `Size`, `Dirty`,
`Fingerprint` and `ModTime`.

| `Dirty` | `Fingerprint` | State |
| --- | --- | --- |
| `true` | Anything | Waiting |
| `false` | Not empty | On Google |
| `false` | Empty | Unknown |
| Unreadable record | | Unknown |

A missing record means the file was cleared, renamed or deleted. On its own it does not
prove an upload.

The exact rules, and what can mislead a reader, are in the
[engine design](design-engine.md).

## Live progress (not checked)

Percentage, speed and time left need rclone's remote control. The plan is to read
`vfs/queue` and `core/stats` over a private Unix socket (`--rc --rc-addr unix://...`) that
only the signed-in user can open. The options, replies and access rules still have to be
checked against rclone 1.76.1.

Turning remote control on restarts the mount, and that sends an upload in progress back to
the start. Without the socket, SKDrive still shows waiting and on Google, and leaves the
progress out.

## Must hold

The [file safety rules](../../philosophies/philosophy-file-safety.md), above all rule 1.

Source: CJB knowledge `0531a73e-c731-4222-94f7-384e2ee2fbd0`, revision 1, and CJB knowledge `db0bff35-bfc6-40e7-b681-0370d28d895d`, revision 1.

---

*Last updated: 25 December 2026. Author(s): ShinkuKira21.*
*This document is a design.*
