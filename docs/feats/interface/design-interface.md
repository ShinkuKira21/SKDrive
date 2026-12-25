# Interface

**Status:** Proposed. It comes from the maintainer's mockups of 25 December 2026, and is waiting
for their approval. The mockups used sample data, so nothing here has been tried against a real
drive.

A clickable [prototype](prototype/index.html) shows it with sample data. It needs the internet to
load Tailwind CSS. It changes no real files, and where it differs from this document, this
document is right.

This design covers the window: its layout, browsing, the right-click menu and how a storage
choice is made. What the choices do to files belongs to [Keep choices](../keep-choices/design-keep-choices.md),
and what the upload states mean belongs to [Upload status](../upload-status/design-upload-status.md).

## Layout

```
+----------------+--------------------------------------------------+
| SKDrive        | <- -> ^   Drive / Folder        [ Search folder ] |
|                +--------------------------------------------------+
| CLOUD DRIVES   | Folder                                   3 items |
|  Drive A     * |                                                  |
|  Drive B     * | NAME        SIZE   MODIFIED  UPLOAD     POLICY   |
|                | Folder      -      Today     On Google  [badge]  |
| WORKSPACE      | File        5 KB   Today     Waiting    [badge]  |
|  Transfers     |                                                  |
|  Settings      |                                                  |
|                |                                                  |
| [connection]   |                                                  |
+----------------+--------------------------------------------------+
|                | Drive / Folder                    upload summary |
+----------------+--------------------------------------------------+
```

| Part | Behaviour |
| --- | --- |
| Cloud drives | One row per mounted drive, found by the engine, never a fixed list. Choosing one opens its top folder. |
| Connection dot | Green only when the engine has checked that the mount answers. Otherwise it says disconnected or unknown, in words as well as colour. It says nothing about uploads. |
| Transfers | Everything waiting or uploading, across all drives. |
| Settings | Opens settings. Its contents are not designed yet. |
| Connection card | Sums up the drives, and names any that is not connected. |
| Back, forward, up | Back and forward follow the history. Up opens the parent folder. |
| Path | Each part opens that folder. |
| Search | Filters the open folder by name. It does not search inside other folders. |
| Status bar | The current place on the left, and what is still waiting or uploading on the right. |

The mockups are dark: a charcoal and blue background, rounded rows and coloured badges. The
window also needs a light theme, and follows the system setting. In a narrow window the
sidebar shrinks to icons.

## Browsing

- One click opens a folder, and one click selects a file.
- Double-clicking a file, or pressing Enter on it, opens it in its default app. A file that is
  not on this PC downloads first, and the window shows that it is downloading.
- Folders come before files.
- Listing a folder never downloads the files in it.
- Only the visible rows are drawn, so a folder of 10,000 files stays smooth.
- Loading, empty, no search results, and "this drive can't be reached" are four different
  messages. A failed listing never looks like an empty folder.

## Upload column

The mockups have no upload state in the file list. This design adds it, because it is why
SKDrive exists: without it, a file still waiting on this PC looks the same as one on Google.

- For Google Drive, it shows Waiting, Uploading, On Google or Unknown, exactly as
  [Upload status](../upload-status/design-upload-status.md) defines them.
- A folder shows the least safe state of anything known inside it.
- The policy badge never stands in for the upload state. "Always on system" says where a file
  is kept, not that Google has it.

## Right-click menu

Right-clicking a row selects it and opens the menu, which always fits inside the window.

| Action | Behaviour |
| --- | --- |
| Download to Desktop | Copies the file or folder to the desktop. The arrow offers "Choose folder". Free space is checked first. |
| Open with VS Code | Opens the file or folder. Shown only when VS Code is installed. A file that is not on this PC downloads as it opens, and saving it starts an upload. |
| Open with Files | Opens a folder in the system's file explorer, or opens the folder a file is in with that file selected. The menu shows the name of the default file explorer, such as Files (Nautilus) on GNOME, or "File Explorer" when the name can't be read. Not available while the drive is disconnected. |
| Policy | The choices below, with a tick on the current one. |
| Rename (F2) | Refuses a name already used in that folder. |
| Delete (Del) | Always asks first. |

Changes made in the file explorer skip SKDrive's own questions, such as the one before Delete.
It can also say a copy is done before Google has the file, so the upload column stays the place
to check. Whether browsing there downloads files to make thumbnails has not been checked.

The Delete question names the item, says that it is removed from the cloud and not only from
this PC, and warns when the item has not finished uploading. If other people can see the folder, it
says they lose the file too. When SKDrive can't tell whether a folder is shared, it says so.

## Policy choices

| In the menu | Badge | Meaning |
| --- | --- | --- |
| Keep on System Always | Always on system | Stays on this PC and opens without the internet |
| Keep for 30 days on system | Keep for 30 days | Stays on this PC until it has not been opened for 30 days, then becomes Cloud only |
| Cloud Only | Cloud only | Not kept on this PC, and downloads when opened |
| Automatic | None | SKDrive decides. This is how everything starts, until someone chooses |

The mockups leave Automatic out. The maintainer decided on 25 December 2026 to keep it
alongside Keep for 30 days. Choosing it in the menu undoes an earlier choice.

- The 30 days start again each time the file is opened, in SKDrive or in any other app (decided
  by the maintainer, 25 December 2026). In a folder, each file has its own 30 days. How SKDrive
  learns that another app opened a file is for Keep choices to design. If it can't tell, the
  file stays.
- rclone's buffer can't keep these files, because it clears uploaded files when it needs the
  space. They need a place of their own.
- A badge changes when the choice has been saved, not when it is clicked.
- Choosing Cloud Only shows how long downloading again would take, before it is applied.
- Nothing is cleared from this PC until rclone has recorded a finished upload, whichever
  choice is made and however old the file is.

## Feedback

- A message says something is done only when the engine confirms it. Until then it says what
  is still happening.
- Every action works from the keyboard: arrows and Enter in the list, the Menu key for the
  menu, and Escape to close. A dialog keeps the focus until it is closed.
- State is always written in words, never shown by colour alone.

## First version

The maintainer decided on 25 December 2026 that everything in this design goes into the first
version, OneDrive included. The queue is not part of it.

The parts still depend on each other, so they are built in this order and released together:

1. The upload-status engine, which everything else relies on.
2. The layout, browsing, the upload column and Transfers.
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

Source: the maintainer's mockups, 25 December 2026. Decisions already approved: CJB knowledge
`db0bff35-bfc6-40e7-b681-0370d28d895d`, revision 1. The prototype notes on CJB are drafts that
have not been approved, so they are not cited as fact.

---

*Last updated: 25 December 2026. Author(s): ShinkuKira21.*
*This document is a design.*
