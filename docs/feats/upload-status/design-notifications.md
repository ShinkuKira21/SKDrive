# Upload notifications

**Status:** Approved by the maintainer on 25 December 2026.

A small background program, with no window, that starts when you sign in. It watches the
Google Drive mounts and shows one notification while files upload, then another when they are
on Google. A tray icon lists what it is doing. It works however the files got there: the file explorer, `cp`, or another app.

## What it shows

| When | Notification |
| --- | --- |
| Uploading, nothing finished yet | **Uploading to Google Drive**: "1 file, 5 GB" |
| Uploading, some finished | **Uploading to Google Drive**: "▓▓▓▓▓░░░░░ 20 of 34 files", then "30 MB of 100 MB" |
| All on Google | **Uploaded to Google Drive**: "34 files are on Google. The originals are safe to delete." |
| Some not confirmed | **Uploads finished, 1 not confirmed**: "33 files are on Google. 1 was renamed, deleted or can't be confirmed, so keep its original." |
| Drive disconnects, or its records can't be read, for 30 seconds during a batch | **Can't check uploads**: "Keep the originals until SKDrive can check again." |

- A batch starts when the first file is waiting and ends when none are. Files added meanwhile
  join it, so the total can grow.
- Files in all drives count together.
- The progress notification appears once a batch has lasted 10 seconds, so saving one small
  document doesn't flash it. The finished one always appears.
- Dismissing the progress notification hides it for the rest of that batch. The finished one
  still appears.
- The bar is drawn with text and counts files. It never looks full before the batch is finished.
- A file edited again before the batch ends goes back to waiting.
- A file whose record stays unreadable for a minute counts as not confirmed, so one bad record
  can't hold a batch open for ever.
- Lock and temporary files that apps make (`.~lock.*#`, `~$*`, `.goutputstream-*`, `.*.swp`) are
  left out. Otherwise opening a document would announce an upload.
- Notifications give counts, not file names, because they can show on the lock screen.

## The progress figures

The engine knows when a whole file has finished, but not how far through it is. So the MB
figure moves only as each file finishes. Until the first one does, no progress is shown, because
"0 MB" for hours looks stuck.

Progress inside a file needs rclone's remote control, which is a separate piece of work (see
[Live progress](design-upload-status.md#live-progress-not-checked)). When it is there, the MB
figure uses it. Nothing else here waits for it.

## Limits in GNOME

Read in the source of GNOME Shell 51.2, and not yet tried on screen:

| What GNOME does | What SKDrive does |
| --- | --- |
| It has no progress bar for app notifications | Shows the figures as text |
| Updating a notification shows its banner again, unless its urgency is low | Sends progress as low urgency. It sits in the notification list and updates quietly |
| Raising the urgency in an update doesn't show a banner | Closes the progress notification and sends a new one when the batch finishes |

The media controls in the same list are a special kind for music players. Posing as a player
to get richer controls is rejected: it would take over the keyboard's play and pause keys.

An extension of SKDrive's own could draw a pinned card with a real progress bar. It is left out,
because it would need checking against every GNOME release. A drawn bar belongs in the window's
Transfers list.

## Tray icon

The icon shows while the program runs. Clicking it opens a menu:

- one line saying what is happening, such as "Uploading: 20 of 34 files"
- up to 10 files that are not on Google yet, then "and 14 more"
- "Recently finished": the last 10, each marked On Google or Not confirmed
- a drive that is disconnected, or a mount service that can't be understood
- "Quit SKDrive", which warns in the menu that uploads carry on without notifications

It uses the StatusNotifierItem standard. GNOME shows those only with the AppIndicator extension.
GNOME's own Status Icons extension draws only the older X11 kind, which Steam uses. Without the
right extension there is no icon, and the notifications still work. If the extension is turned on
later, the icon appears then.

## How it runs

- A systemd user service, started with the desktop session and restarted if it crashes. It can
  be turned off. `background/install.sh` sets it up for one user, and `--remove` undoes it.
- It is the only program that opens the engine's saved state. Two would overwrite each other's
  record of what has been announced. The window will ask this program instead of opening the
  engine itself, so closing the window loses nothing. A second copy refuses to start.
- It scans every 3 seconds. rclone waits 5 seconds by default before uploading a closed file,
  so a small file is always seen waiting first. If a mount sets a shorter wait, small uploads
  can be missed.
- The batch is saved, so after a restart it carries on instead of starting again. It is forgotten
  only once GNOME has accepted the finished notification. If the program is killed at exactly that
  moment, the notification can appear twice, which is better than not at all.
- It only reads. It never changes the mounts or the files.

## How it will be checked

- Unit tests for batches: files joining, an edit during an upload, unconfirmed files, a restart
  part-way, and an unreadable buffer.
- Each notification seen on a real GNOME desktop, including that progress doesn't keep popping
  up.
- Test files copied with the file explorer into a folder made for the test, never a shared one,
  and read back from Google after "Uploaded".
- It starts after signing out and in again, with the maintainer's agreement.
- Its processor and disk use while idle, measured and reported.

## Must hold

The [file safety rules](../../philosophies/philosophy-file-safety.md), above all rule 1.

---

*Last updated: 25 December 2026. Author(s): ShinkuKira21.*
*This document is a design.*
