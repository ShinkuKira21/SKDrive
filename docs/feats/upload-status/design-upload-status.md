# Upload status

**Status:** Built. Reading a file's state comes from checked records. Live progress
has been checked with one real upload.

## What it shows

| State | Meaning | Safe to delete the original? |
| --- | --- | --- |
| Waiting | Only on this PC | No |
| Uploading | On its way, with percentage and time left when they are known | No |
| Finishing | rclone has just recorded the upload, and SKDrive looks once more to be sure | Not yet |
| On Google | rclone recorded a finished upload | Yes |
| Nothing waiting | The drive lists it and rclone has no record of it ([why](design-window-link.md#files-with-no-upload-record)) | Check on Google first |
| Unknown | The record is unreadable or unclear, or the drive can't be checked | No |

A notification says when an upload has finished and the original is safe to delete.

## Reading a file's state

A mounted Google Drive folder writes to rclone's buffer first. Each buffered file has a JSON
record under `<buffer>/vfsMeta/<remote>/<path>`. The fields used are `Size`, `Dirty`,
`Fingerprint` and `ModTime`.

| `Dirty` | `Fingerprint` | State |
| --- | --- | --- |
| `true` | Anything | Waiting |
| `false` | Not empty | On Google |
| `false` | Empty | Unknown, unless it is [only a leftover](design-engine.md#rules) of a deleted file |
| Unreadable record | | Unknown |

A missing record means the file was cleared, renamed or deleted. On its own it does not
prove an upload.

The exact rules, and what can mislead a reader, are in the
[engine design](design-engine.md).

<a id="live-progress-not-checked"></a>

## Live progress

Percentage, speed and time left come from rclone's remote control, over a private Unix socket
that only the signed-in user can open. Without the socket, SKDrive still shows waiting and on
Google, and leaves the progress out. How it works is in the
[live progress design](design-live-progress.md).

## Must hold

The [file safety rules](../../philosophies/philosophy-file-safety.md), above all rule 1.

Source: CJB knowledge `0531a73e-c731-4222-94f7-384e2ee2fbd0`, revision 1, and CJB knowledge `db0bff35-bfc6-40e7-b681-0370d28d895d`, revision 1.

---

*Last updated: 27 December 2026. Author(s): ShinkuKira21.*
*This document is a design.*
