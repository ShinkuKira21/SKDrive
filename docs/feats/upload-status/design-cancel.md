# Cancelling downloads and uploads

**Status:** Approved by the maintainer on 29 December 2026. Built, and tested in a sandbox with a real rclone, the real panel and
GNOME Files, not yet on Google Drive.

Opening, searching or previewing files on a drive can start large downloads that nobody wanted. The
[panel](design-notifications.md#the-panel) can stop them, and can take back a new upload.

## What rclone allows

Tested with rclone 1.76.1 and a local folder as the remote.

| Question | Result |
| --- | --- |
| Can rclone cancel a mount's download? | No. It has no command for it, and SKDrive's socket may only ask questions |
| What ends a download? | The program that is reading the file stops. rclone still fetched about 16 MB more of each file, which took 9 to 20 seconds at the tests' 3 to 4 MB/s |
| What cancels the upload of a new file? | Removing it from the drive. A copy made just before was whole |
| And of an edit to a file already on Google? | Nothing safe. Removing it deletes Google's older version, and renaming it uploads it under the new name |
| Do the buffer's records tell the two apart? | Not always. An app that saves by renaming over the old file leaves a record like a new file's |

## The panel

| Part | What it does |
| --- | --- |
| Strip above the list | "Downloading cloud-only files \| 3 total", with **Cancel all**. It is there only while something is downloading, and never cancels an upload |
| X on a download | Stops the program that is reading the file, after asking |
| X on an upload | Saves a copy on this PC, then takes the file off the drive |

Before a program is stopped, the strip names it and says that anything else it is doing stops too. Files closes all its
windows, for example. SKDrive's own downloads stop without a question, because nothing else is lost.

## Rules for downloads

| # | Rule | Why |
| --- | --- | --- |
| 1 | Only programs that were named and agreed to are stopped, and only if they still have one of the files open | Another program may have the same number by then |
| 2 | A program is asked to end (SIGTERM), never killed | It may have work to save |
| 3 | The desktop itself and the session's own services are never stopped | That would sign the person out |
| 4 | If no program can be found, or one carries on, the panel says so | It must not look cancelled when it isn't |

## Rules for uploads

| # | Rule | Why |
| --- | --- | --- |
| 5 | The copy is written, flushed and read back, and matches, before the file is taken off the drive | It may be the only one ([file safety](../../philosophies/philosophy-file-safety.md), rule 2) |
| 6 | Google is asked first. If it has a file of that name, or can't be asked, nothing is cancelled | Removing the edit would delete Google's version, and the records can't always tell |
| 7 | A file that a program still has open, or that changed during the copy, is left alone | The copy would be incomplete |
| 8 | An upload that finishes meanwhile is left alone, and the extra copy is removed | There is nothing left to cancel |
| 9 | Room for the copy is checked first | File safety, rule 4 |

An edit that the records do recognise gets no X at all. The copy goes to **Cancelled uploads** in the Downloads folder, and never
replaces anything there. A notification says how it ended, because the panel may be closed by then. The file then leaves the lists,
and is not reported as Not confirmed.

## Known limits

- A program that is stopped can leave its own unfinished file behind. GNOME Files left a partial copy where it was copying to.
- SKDrive's window stopping its own download when told by the panel is tested only up to the message, not in the window.
- A program that opened the file inside a sandbox, such as a Flatpak app, may not be found.
- What was downloaded already stays in the buffer until rclone clears it.
- Between the last check and the removal there is a moment in which an upload can finish. The file then goes to Google's bin, and the
  copy is still on this PC.
- The window's Transfers list has no cancel buttons yet.

Source: CJB knowledge `75367f96-f43d-4459-88e0-0f1ddf58eb08`, revision 1, and CJB job `f2f5bef7-b9b1-4762-994c-e403929246ff`.

---

*Last updated: 29 December 2026. Author(s): ShinkuKira21.*
*This document is a design.*
