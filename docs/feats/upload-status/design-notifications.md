# Upload notifications

**Status:** Approved by the maintainer on 25 December 2026.

A small background program, with no window, that starts when you sign in. It watches the
Google Drive mounts and shows one notification while files upload, then another when they are
on Google. It works however the files got there: the file explorer, `cp`, or another app.

## What it shows

| When | Notification |
| --- | --- |
| Uploading, nothing finished yet | **Uploading to Google Drive**: "1 file, 5 GB" |
| Uploading, some finished | **Uploading to Google Drive**: "▓▓▓▓▓░░░░░ 20/34 files \| 30 MB/100 MB" |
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
- Progress fits on one line, because GNOME hides the rest until the notification is expanded.
- The bar is drawn with text and counts files. It never looks full before the batch is finished.
- A file edited again before the batch ends goes back to waiting.
- A file whose record stays unreadable for a minute counts as not confirmed, so one bad record
  can't hold a batch open for ever.
- Lock and temporary files that apps make (`.~lock.*#`, `~$*`, `.goutputstream-*`, `.*.swp`) are
  left out. Otherwise opening a document would announce an upload.
- Every notification except progress has an **Open SKDrive** button, when the window is installed. Asked for by
  the maintainer on 26 December 2026.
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

Once the window is [in the app menu](../interface/design-interface.md#logo-and-icon), GNOME also puts SKDrive's icon
on each notification, and clicking one opens the window. Until then it shows neither.

An extension of SKDrive's own could draw a pinned card with a real progress bar. It is left out,
because it would need checking against every GNOME release. A drawn bar belongs in the window's
Transfers list.

## The top bar icon

Decided by the maintainer on 26 December 2026, replacing the decision of 25 December to have none.
While this program runs, SKDrive's icon shows in the top bar, so it can be seen and its window opened.

- It needs GNOME's own Status Icons extension, which shows only the older X11 kind of icon. SKDrive draws
  that kind, through Xwayland. The newer kind would need another extension.
- A click opens a [small panel](#the-panel) of uploads. A middle click, or Enter with the icon selected, opens the window.
  If a window is open, it comes to the front instead, on every way of starting SKDrive.
- A right-click shows a menu: **Open SKDrive** and **Exit SKDrive**. It is drawn by a small program of its
  own, `skdrive-menu`, that runs only while the menu is open. Escape, a second right-click or a click in
  another window closes it. A click on the empty desktop doesn't, because GNOME doesn't tell X11 windows.
- Exit closes the window and stops this program, so there are no notifications until it is turned on in
  the window or the next sign-in. A window that is busy with a file stays open. Uploads carry on, because rclone does them, and what was seen is kept for next time.
- The window is started outside this service, so stopping or updating the service doesn't close it.
- The icon has a black background, like GNOME's top bar. GNOME Shell 51 crashes, and ends the session, if a
  tray icon is see-through, so it must never be. Test any change to it in a separate hidden GNOME first.
- The icon is a plain gold phoenix that fills the space, with no circle, and shows whether SKDrive is busy.
  Chosen by the maintainer on 26 December 2026, because the logo's phoenix in a circle was hard to see
  at this size. The [window's status button](../interface/design-interface.md#status-button) keeps the logo's phoenix.

  | Icon | When |
  | --- | --- |
  | Idle: phoenix resting in a crescent moon | SKDrive knows of no file still waiting, and nothing is downloading |
  | Busy: phoenix in flight | Any file is waiting or uploading, also while its drive can't be checked, or any app is downloading a file from a drive |

- Between scans it asks rclone once a second whether anything is moving, so the icon changes within about a second. Downloads
  were added on 27 December 2026, when the maintainer saw the window say Downloading while the icon rested.

- The idle icon is not a promise that a file is on Google. Only the notifications and the window say that.
- The icon names its smallest size, because Xfce hides one that doesn't.
- Without the extension or X11 there is no icon, and nothing else changes. SKDrive waits, and the icon
  appears when the extension is turned on.

### The panel

Asked for by the maintainer on 26 December 2026, like OneDrive's on Windows. Until then a click opened the window.

| Part | What it shows |
| --- | --- |
| Top | SKDrive's logo and name, as in the window. Below them, how many files aren't on Google yet, "No uploads waiting", or why SKDrive can't say. On the right, **Clear** |
| List | Files uploading, then finishing, then waiting, then downloading, then unknown, then uploads and [downloads](design-window-link.md#downloads) that ended, with the newest first. A file that is moving has a progress bar |
| Bottom | **Open in SKDrive**, which opens the window |

- It says the same as the window's Transfers list, from the same [link](design-window-link.md), and changes while it is open.
- Until the first check arrives, up to 3 seconds, the top says **Checking**. It never says that nothing is waiting before then.
  Files already known are listed straight away.
- Each row has the file's name, its drive and folder, and its state. A finished file has a tick only while it is
  [still in the drive](design-window-link.md#finished-files).
- It lists at most 30 files, and says how many more there are.
- **Clear** empties the list of everything that has ended, Not confirmed included, here and in the window's Transfers. Files
  still moving, waiting or unknown stay. It changes only the list, never a file. It is there only when something can be
  cleared. Asked for by the maintainer on 27 December 2026.
- A strip above the list counts the downloads and has **Cancel all**, and files that can be cancelled have an X. See
  [Cancelling](design-cancel.md).
- `skdrive-menu` draws it, so it runs only while it is open, and closes in the same ways as the menu. Another click on
  the icon closes it too. If it can't be shown, the click opens the window instead.
- It follows GNOME's light or dark style.

## How it runs

- A systemd user service, started with the desktop session and restarted if it crashes. `background/install.sh`
  sets it up for one user, and `--remove` undoes it.
- systemd is told that the desktop session has started by GNOME and KDE Plasma, but not by every desktop. Xfce
  is one that doesn't. `install.sh` therefore also adds a sign-in entry, `skdrive-background.desktop`, that starts
  the service on other desktops. It does nothing if the service is already running or was turned off.
- It can be turned off [in Settings](../interface/design-interface.md#running-in-the-background). Stopping it closes the
  progress notification, which would otherwise never change again. Updating it with `install.sh` leaves it off.
- It is the only program that opens the engine's saved state. Two would overwrite each other's
  record of what has been announced. The window is told what this program sees, over a
  private socket (see [the window link](design-window-link.md)), so closing the window loses
  nothing. If the socket can't be opened, the notifications carry on without it. A second copy refuses to start.
- It scans every 3 seconds. rclone waits 5 seconds by default before uploading a closed file,
  so a small file is always seen waiting first. If a mount sets a shorter wait, small uploads
  can be missed.
- The batch is saved, so after a restart it carries on instead of starting again. It is forgotten
  only once GNOME has accepted the finished notification. If the program is killed at exactly that
  moment, the notification can appear twice, which is better than not at all.
  Killed just as progress first appears, it can leave an old progress notification to dismiss.
- The part that watches uploads only reads. It never changes the mounts or the files. The same program also looks after
  [the storage choices](../keep-choices/design-keep-choices.md), which has its own rules for that.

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

*Last updated: 29 December 2026. Author(s): ShinkuKira21.*
*This document is a design.*
