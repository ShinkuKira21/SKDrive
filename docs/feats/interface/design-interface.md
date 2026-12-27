# Interface

**Status:** Built, except for OneDrive and the note on shared items. Approved by the maintainer on 25 December 2026, with its prototype. It comes from
their mockups of the same day. The prototype uses sample data, and the window itself has
been tried only in a sandbox with local folders. Layout, browsing, the upload column, the details
panel, Transfers, the right-click menu, the file actions and the storage choices are built.

A clickable [prototype](prototype/index.html) shows it with sample data. It needs the internet to
load Tailwind CSS and its icons. It changes no real files, and where it differs from this document, this
document is right.

This design covers the window: its layout, browsing, the right-click menu and how a storage
choice is made. What the choices do to files belongs to [Keep choices](../keep-choices/design-keep-choices.md),
and what the upload states mean belongs to [Upload status](../upload-status/design-upload-status.md).

## Layout

```
+----------------+------------------------------------+----------------+
| SKDrive        | <- -> ^  Drive > Folder  [ Search ] [details]      |
|                +------------------------------------+----------------+
|  Drive A       | Name      Upload    Storage  Size  | File name      |
|  Drive B       | Folder    2 not on Google  ...     | [Open] ...     |
|                | File      On Google        ...     |                |
|                |                                    | Upload status  |
| [transfers]    |                                    | Where to keep  |
|  Settings      |                                    | Open with      |
+----------------+------------------------------------+----------------+
```

| Part | Behaviour |
| --- | --- |
| Drives | One row per mounted drive, found by the engine, never a fixed list. Choosing one opens its top folder. A drive that doesn't answer says Disconnected. A working one says nothing. |
| Transfers | The status button, always visible. See [below](#status-button). |
| Settings | Opens settings: the theme, [which apps the two Open buttons use](#opening-outside-skdrive), and [running in the background](#running-in-the-background). |
| Back, forward, up | Back and forward follow the history. Up opens the parent folder. |
| Path | Each part opens that folder. |
| Search | Filters the open folder by name. It does not search inside other folders. |
| Details | Everything about the selection, or about the open folder when nothing is selected. It can be hidden. |

### Status button

Asked for by the maintainer on 26 December 2026. It uses the phoenix from the
logo, and it works in two ways the maintainer asked for:

- **Pointing at it** extends the slim box upwards. The phoenix shrinks into its heading, and below it are the lists:
  **Current**, with every file that is downloading, uploading or waiting and its progress bar, and **Completed**,
  with the files now on Google. It closes when the pointer leaves, or on Esc.
- **Clicking it**, or the **Maximise** button in the list, opens the Transfers view: the same files across the whole
  window, with their folders and sizes. Back returns to the files. The keyboard opens this view too.

Files SKDrive couldn't confirm are listed apart, never as completed. A download can be stopped in both places, and
clicking a file shows it in its folder. A narrow window has no room in the sidebar, so there the list opens beside it.

| Looks | Says | When |
| --- | --- | --- |
| Gold phoenix, clear background | Idle | Nothing is downloading, and no upload is waiting |
| Navy phoenix, gold background | Uploading…, Downloading… or Waiting to upload… | Anything is moving or waiting, with counts and the upload progress |
| Grey phoenix, clear background | Why uploads can't be checked | The background program or every drive can't be read. It never says Idle then |

The phoenix is large, with the words under it. It gets smaller in a short window, and stands alone with a
count in a narrow one. The gold is darker in the light theme, so it can be seen. Downloads are those of this window,
which can be stopped here, and [those of any other app](../upload-status/design-window-link.md#downloads). The top bar icon
flies for both too.

The [top bar icon](../upload-status/design-notifications.md#the-top-bar-icon) has different phoenixes, on purpose. It is
tiny, so it needs plain shapes. This button is large enough for the logo's. The maintainer chose to keep
them apart on 26 December 2026.

The window has a dark and a light theme, and follows the system setting. In a narrow window
the sidebar shrinks to icons, and the details panel starts closed and opens over the list.

## Logo and icon

Chosen by the maintainer on 26 December 2026.

| Version | Where it is used |
| --- | --- |
| Logo: a penguin on a cloud, holding a folder with a gold phoenix | App icon above 32 pixels, the sidebar and the README |
| Small icon: the penguin's head on the cloud | App icon at 32 pixels and below, and the narrow sidebar. The logo's details blur at that size |
| Name: the SKDrive lettering, brighter on dark and deeper on light | The sidebar and the README |

- `src-tauri/install.sh` builds the window and adds it to the app menu for one user, with its icons.
  `--remove` undoes it.
- The top bar has [its own icons](../upload-status/design-notifications.md#the-top-bar-icon), two gold phoenixes
  drawn for its tiny size. They are not the logo's phoenix.
- The logo never carries a tick. In SKDrive a tick means a file is on Google, and the logo is always showing.
- The pictures were drafted with the Juggernaut XL v9 image model, then redrawn as vector shapes.

## Browsing

- One click selects, and a double-click opens, for files and folders alike. The mockups opened
  folders with one click. That was changed because it left no simple way to select a folder.
- A file opens in its default app. A file that is not on this PC downloads first, with the
  progress shown on its row.
- When no app knows a file, the system's own app chooser opens instead, listing the installed apps.
  Closing it is not an error.
- Several items can be selected with their checkboxes, Ctrl, Shift or Ctrl+A.
- Clicking a column heading sorts by it.
- Folders come before files.
- Listing a folder never downloads the files in it.
- Only the visible rows are drawn, so a folder of 10,000 files stays smooth.
- Loading, empty, no search results, and "this drive can't be reached" are four different
  messages. A failed listing never looks like an empty folder.
- A folder is only called empty once Google has said so too. See [What Google has](#what-google-has).

### What Google has

Asked for by the maintainer on 26 December 2026. rclone remembers each folder's list, for up to 5 minutes unless
its service says otherwise. A file added on Google's website or another device can be missing from the
mounted folder until then, in SKDrive and in every other app. SKDrive used to call such a folder empty.

So SKDrive shows the mounted folder at once, then asks Google itself what is in it. It starts a separate rclone that only
reads one folder's names, with the sign-in rclone already has. The mount is not touched.

| Google's answer | What the window shows |
| --- | --- |
| The same names | The list, or "This folder is empty" |
| More names | The list, and above it the names that are on Google but not on this PC yet |
| No answer | The list, and a line saying that recent changes may be missing. An empty list says that Google couldn't be asked |
| Can't be compared | As now. An empty list says that new files can take a few minutes to show |

- It asks when a folder is opened, on F5, on coming back to the window, and once a minute while a folder stays open. It
  never asks twice at once, and gives up after 20 seconds.
- The extra names can't be opened, renamed or deleted from there. They become ordinary rows when the mount has them.
- The mounted folder is listed before and after Google answers. A name in either list is not extra, so a file that arrives
  or is deleted meanwhile is not mistaken for one.
- A service can hide files with `--exclude`, and those must not be called missing. SKDrive passes the same rules on. When it
  can't be sure what they mean for the open folder, or the service uses other filters, it doesn't compare.
- Files that have gone from Google but are still listed are not pointed out.

Making the mount refresh was tried first in a sandbox, and rejected. rclone's `vfs/refresh` is refused on
[SKDrive's private socket](../upload-status/design-live-progress.md), and allowing it would allow much more. A `SIGHUP` signal
sent while offline left the whole mount giving errors to every app until the connection returned.

## Shared with me

Asked for by the maintainer on 27 December 2026. Google keeps what other people have shared in a list of its own, outside
My Drive. It gets its own row in the sidebar, with an icon of two people and always last. Adding it takes
[one more mount service](../../../README.md#shared-with-me), with rclone's `--drive-shared-with-me`.

**It is for looking, opening and downloading only.** The service must have `--read-only`, so no other app can change
anything through it either. Without that, the drive is listed under Drives SKDrive can't use, and the reason says what to add.

- These files belong to other people, and a rename or delete can reach everyone who has them.
- A new file put at the top of Shared with me can't become shared by being there.
- Changing things there can't be tested without changing someone's shared folder, which the
  [file safety rules](../../philosophies/philosophy-file-safety.md) forbid.

| Part | In Shared with me |
| --- | --- |
| Browsing, search, Open, Open in Terminal, Download | As in any drive |
| Rename, Delete and Policy | Not offered. The window and the background program refuse them too |
| Upload status in the details panel | Says that it is only for looking, instead of anything about originals |
| [What Google has](#what-google-has) | Compared with Shared with me itself |

Checked on 27 December 2026 with rclone 1.76.1: a real Shared with me listed the same names in the mount and from Google, and
refused writing. The window was tried with a local folder standing in for it. Opening a real shared file was not tried.

Editing a shared file still works on Google's website, or through a shortcut to it in My Drive. Shared with me lists items by
name, so when two people share something with the same name, the mounted folder may show only one of them.

## Upload column

The mockups have no upload state in the file list. This design adds it, because it is why
SKDrive exists: without it, a file still waiting on this PC looks the same as one on Google.

- For Google Drive, it shows Waiting, Uploading, Finishing, On Google, Nothing waiting or Unknown, exactly as
  [Upload status](../upload-status/design-upload-status.md) defines them.
- A folder says how many files inside it are not on Google yet. With none, it says
  Unknown if anything inside is, and Nothing waiting otherwise.
- Only files that still need care stand out in colour. On Google and Nothing waiting
  are quiet.
- The storage column never stands in for the upload state. "Always on PC" says where a file
  is kept, not that Google has it.

## Details panel

The panel puts the common jobs one click away, so nothing depends on finding the right-click
menu:

- the upload status in a sentence, ending with whether the original is safe to delete
- the storage choices, each with a line saying what it does
- [Open and Open in Terminal](#opening-outside-skdrive). Open's arrow holds more ways to open: Open with… and
  Open with VS Code
- Download, Rename and Delete
- a note when the item is shared

## Opening outside SKDrive

Decided by the maintainer on 26 December 2026. The details panel has two buttons, and both open
something outside SKDrive. A double-click or Enter still opens a folder inside it.

| Button | On a folder | On a file |
| --- | --- | --- |
| Open | Opens it in the file explorer | Opens it in its default app, downloading it first if needed |
| Open in Terminal | Opens a terminal there | Opens a terminal in the folder it is in |

With nothing selected, the buttons act on the folder being browsed. With several items selected they
are not shown.

Settings chooses the file explorer and the terminal from those installed on this PC. System default is
chosen to begin with, and names the app when it can. If a chosen app is removed, the system default is used.

- The system's file explorer is whatever opens folders by default.
- Linux has no agreed default terminal. `xdg-terminal-exec` decides when it is installed. Otherwise it
  is the desktop's own terminal, or else the first one found.
- The window can only name an app from the installed list. It can never pass on a command to run.
- When the drive is disconnected, nothing opens and a message says why.

## Running in the background

Asked for by the maintainer on 26 December 2026. Settings has one switch, **Start at sign-in and run in the
background**. It is on after installing.

| Switch | What happens |
| --- | --- |
| Off | The [background program](../upload-status/design-notifications.md) stops now, and doesn't start at sign-in |
| On | It starts now, and at every sign-in |

- Off means no notifications, no top bar icon, and Unknown for every upload state. The window stays open.
- It never touches rclone. The drives have services of their own, so they still start and upload. The switch says so.
- The switch shows what the system says, not what was last chosen here. If the program was closed from its top bar menu,
  the switch stays on and says that it starts at the next sign-in.
- If the background program isn't installed, the switch can't be used and says why.

Removing SKDrive with `install.sh --remove` closes its window first. If a download, rename or delete is still running,
nothing is removed and it says to close the window.

## Right-click menu

| Right-click on | Menu |
| --- | --- |
| A folder | Open in SKDrive (Enter), Open in the file explorer, Open in Terminal, Open with VS Code |
| A file | Open (Enter), Open with…, Open with VS Code, then the folder it is in: Show Folder in the file explorer, Open in Terminal |
| Several selected items | Policy, Download to Desktop, Download to…, Delete |
| Empty space | The open folder: Open in the file explorer, Open in Terminal, Open with VS Code, Refresh (F5) |

The menus for a file and for a folder end with Policy, Download to Desktop, Download to…, Rename and Delete.

The file explorer is named, such as Open in Files. While a file is downloading to be opened, its menu offers only
Stop downloading and the choices for its folder. Showing a file's folder does not select the file there yet.

Right-clicking a row selects it and opens the menu, which always fits inside the window. The
button at the end of each row opens the same menu.

| Action | Behaviour |
| --- | --- |
| Download to Desktop (Ctrl+D) | Copies the files and folders to the desktop. Download to… asks for a folder first. See [Download](#download). |
| Open with… | Shows the system's app chooser for one file. A file that is not on this PC downloads first. |
| Open with VS Code | Opens the file or folder. Shown only when VS Code is installed. A file that is not on this PC downloads first, and saving it starts an upload. |
| Open with Files | Opens a folder in the file explorer chosen in Settings, or opens the folder a file is in with that file selected. The menu shows the file explorer's name, such as Files on GNOME, or "File Explorer" when the name can't be read. Not available while the drive is disconnected. |
| Policy | Opens the choices below inside the menu, with a tick on the current one. |
| Rename (F2) | Edits the name in the list. Enter saves and Esc cancels. Refuses a name already used in that folder. |
| Delete (Del) | Always asks first. |

Changes made in the file explorer skip SKDrive's own questions, such as the one before Delete.
It can also say a copy is done before Google has the file, so the upload column stays the place
to check.

Opening a folder in GNOME Files downloads its pictures to make thumbnails, even with its thumbnail setting on
local files only. Checked on 26 December 2026 with GNOME Files and four small pictures on a test rclone mount.
SKDrive's own list never downloads files.

### Download

- Free space is checked for the whole download before it starts, both where it is going and in the buffer.
- Nothing is ever overwritten. If the name is taken, the copy gets a number, such as Report (1).pdf.
- Each file or folder appears under its own name only once all of it is there. Stopping or failing
  leaves nothing behind for that item. A forced shutdown can leave a hidden `.skdrive-….part` behind.
- Closing the window stops a download and clears away its unfinished copy. Exit in the top bar icon's menu
  leaves the window open while a download or rename is running.
- It can't go into a cloud drive, because that would be an upload.
- Google Docs, Sheets and Slides can come out of the drive empty. They are left out, and the message says so.

### Rename and Delete

- Both can be used while a file is waiting to upload. On a test rclone mount, a renamed file or folder
  uploaded under its new name, and a deleted file was never uploaded.
- rclone can't refuse to overwrite by itself, so SKDrive looks for the new name just before renaming.
- SKDrive says something is renamed or deleted only after looking again to see that it is.
- A folder's files are deleted one at a time, so each one goes into Google's Trash by itself.
- **Folder shortcuts are never deleted here.** Google Drive lets a folder be only a shortcut to one kept somewhere else.
  The mount shows it as an ordinary folder, and rclone's manual warns that deleting it through a mount deletes the real
  files. So SKDrive asks Google first. If the folder is a shortcut, or holds one at any depth, or Google
  can't be asked, nothing is deleted and the message says why. A shortcut to a file is safe: only the shortcut goes.
- If deleting a folder stops part-way, the message says it was only partly deleted.
- SKDrive can't tell whether a folder is shared: the mount doesn't say, and it doesn't read
  rclone's configuration. So the Delete question always says that other people may lose it too.

The Delete question names the item, says that it is removed from the cloud and not only from
this PC, and warns when the item has not finished uploading. If other people can see the folder, it
says they lose the file too. When SKDrive can't tell whether a folder is shared, it says so.

## Policy choices

| In the menu | In the list | Meaning |
| --- | --- | --- |
| Always on PC | Always on PC | Stays on this PC and opens without the internet |
| Keep on PC for 30 days | Keep for 30 days | Stays on this PC until it has not been opened for 30 days, then becomes Cloud only |
| Cloud only | Cloud only | Not kept on this PC, and downloads when opened |
| Automatic | Automatic | SKDrive decides. This is how everything starts, until someone chooses |

The mockups leave Automatic out. The maintainer decided on 25 December 2026 to keep it
alongside Keep for 30 days. Choosing it in the menu undoes an earlier choice.

- The 30 days start again each time the file is opened, in SKDrive or in any other app (decided
  by the maintainer, 25 December 2026). In a folder, each file has its own 30 days. How SKDrive
  learns that another app opened a file is for Keep choices to design. If it can't tell, the
  file stays.
- rclone's buffer can't keep these files, because it clears uploaded files when it needs the
  space. They need a place of their own.
- The list changes when the choice has been saved, not when it is clicked.
- Cloud Only always shows how long downloading again would take, so it is seen before it is
  chosen.
- A choice and a rename can be undone from the message that confirms them.
- Nothing is cleared from this PC until rclone has recorded a finished upload, whichever
  choice is made and however old the file is.

## Feedback

- A message says something is done only when the engine confirms it. Until then it says what
  is still happening.
- Every action works from the keyboard: arrows, Space and Enter in the list, the Menu key for
  the menu, and Escape to close. A dialog keeps the focus until it is closed.
- State is always written in words, never shown by colour alone.

## First version

The maintainer decided on 25 December 2026 that everything in this design goes into the first
version, OneDrive included. The queue is not part of it.

The parts still depend on each other, so they are built in this order and released together:

1. The upload-status engine, which everything else relies on.
2. The layout, browsing, the upload column, the details panel and Transfers.
3. Open with Files, Open with VS Code, Download, Rename and Delete.
4. The Policy menu, once [Keep choices](../keep-choices/design-keep-choices.md) is designed and
   approved. It is the largest part still undesigned.

### OneDrive

- It appears in the sidebar once it is mounted, like any other drive. SKDrive does not set up
  the sign-in in this version.
- Its files show Unknown in the upload column until reading their state has been checked against
  real OneDrive uploads. The records were checked only for Google Drive.
- Until then, Keep for 30 days and Cloud Only are not offered for it, because SKDrive can't tell
  whether a file is safe to clear from this PC.

## Not included

- The first mockup's plainer layout. The later two replace it.
- Its grid button, because no grid view has been designed.
- The queue's planned view, which has [its own design](../queue/design-queue.md).

## Must hold

The [file safety rules](../../philosophies/philosophy-file-safety.md), above all rules 1, 2
and 4.

Source: the maintainer's mockups, 25 December 2026, and CJB knowledge
`db0bff35-bfc6-40e7-b681-0370d28d895d`, revision 4.

---

*Last updated: 27 December 2026. Author(s): ShinkuKira21.*
*This document is a design.*
