# Roadmap

## Why SKDrive exists

GNOME Files says a copy into a Google Drive folder is done when the file has only reached a
buffer on the PC. The upload can take hours more. Nothing shows that, so it is easy to
delete an original too early. File operations also can't be queued: a file can't be renamed
at its new place until the move has finished.

## Decisions

- The name is SKDrive.
- It uses Tauri v2, with a Rust engine separate from the window. If the window crashes, file
  work carries on.
- rclone is the hidden engine for the cloud drives. The person using SKDrive never sees or types
  an rclone command.
- Plain `cp` and `mv` into the Google folders must keep working without the app.
- The first target is Arch Linux with GNOME.
- OneDrive is included as well as Google Drive. Its files show as unknown until reading their
  upload state has been checked.

## Order

| Step | Feature | What it gives | Status |
| --- | --- | --- | --- |
| 1 | [Upload status](../feats/upload-status/design-upload-status.md) | Waiting, uploading with percentage and time left, on Google, and a notification when it is safe to delete the original | Proposed |
| 2 | [Keep choices](../feats/keep-choices/design-keep-choices.md) | Keep on this PC, Keep for 30 days, Automatic or Cloud only, for each file or folder | Approved |
| 3 | [Queue](../feats/queue/design-queue.md) | Move, rename at the new place, then copy from there, all queued in advance | Proposed |
| 4 | [File explorer](../feats/interface/design-interface.md) | Browsing, a details panel, and actions: download, open, rename and delete | Approved |

The first version has steps 1, 2 and 4 together. The queue follows.

Statuses are defined in the [working protocol](../working-protocol.md#feature-status).

Source: CJB knowledge `db0bff35-bfc6-40e7-b681-0370d28d895d`, revision 4.

---

*Last updated: 26 December 2026. Author(s): ShinkuKira21.*
*This document is a plan.*
