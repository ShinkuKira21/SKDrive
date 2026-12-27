# Keep choices

**Status:** Approved on 26 December 2026, and built the same day except for [what is left out](#not-built-yet).
Where building it changed the approved text, [Changed while building](#changed-while-building) says how.

Each file or folder gets one of four choices. The menu, the wording and the list column are in
[Interface](../interface/design-interface.md#policy-choices). This document says what each choice
does to files.

## The recommendation

SKDrive keeps its own copy of a kept file in an ordinary folder, the **kept folder**, beside
rclone's buffer. rclone does every download and upload. The Google folder and rclone's mount stay
exactly as they are now.

| Choice | What SKDrive does |
| --- | --- |
| Keep on this PC | Downloads a copy into the kept folder and refreshes it when Google's changes |
| Keep for 30 days | The same, until the file has not been opened for 30 days. Then it becomes Cloud only |
| Automatic | Nothing. rclone's buffer holds a file while it is in use and for about an hour after, within its size limit |
| Cloud only | Removes the kept copy once it is safe to. The buffer clears its own copy as usual |

A choice on a folder covers everything in it, including files added later. A choice on something
inside it wins over the folder's. Automatic removes a choice, so an item inside a kept folder
follows the folder again. For an item with no kept folder above it, Automatic and Cloud only
therefore do nearly the same thing.

### Files copied in

Settings has **Policy for new files**, with the four choices. It starts as Keep on this PC (decided
by the maintainer, 26 December 2026).

- It applies to files added to a Google folder from this PC, in any app. rclone's record of a new
  file has no fingerprint yet, which tells it apart from an edit.
- A choice already made on the folder wins over it.
- Files already on Google, or added from another device, stay Automatic. Otherwise the setting
  would download the whole drive.
- Changing the setting affects only files added afterwards.
- If there is no room to keep a new file, or it was added and uploaded while the background program
  was off, it stays Automatic. For lack of room, SKDrive also says so.
- On a drive where the chosen policy isn't offered, new files are Automatic.

The file that was copied from, such as one in Downloads, is never touched.

### Cloud only during an upload

The upload always finishes first. The list says **Cloud only after upload** until rclone has recorded
it as finished. Then the kept copy goes, once every check under Clearing a copy passes, and the
buffer's copy goes as usual, about an hour after it was last used.

### What this gives, and what it doesn't

| | Online | Offline |
| --- | --- | --- |
| Open a kept file in SKDrive | Opens the kept copy | Opens the kept copy |
| Open it from the kept folder, in any app | Works | Works |
| Open it from the Google folder, in any app | Works as now, through the buffer | **Doesn't work** |

The last cell is the price of this approach. Removing it needs a filesystem of our own
(approach 4), which can be added later without changing the choices or the kept folder.

## Approaches compared

| # | Approach | Disk space | After a crash | Result |
| --- | --- | --- | --- | --- |
| 1 | A longer timer on rclone's buffer | One copy, but one rule for the whole drive | As now | Rejected. It has no choice per file, and buffered files don't open offline |
| 2 | rclone's `union`: the kept folder and Google joined in one mount | Two copies while in use | Can lose an edit | Rejected, see below |
| 3 | **A kept folder beside the mount** | Two copies while also in the buffer | The Google folder is unaffected | **Recommended** |
| 4 | SKDrive's own filesystem in front of the mount | One or two copies | Every app loses the whole Google folder until it restarts | Not now. A fault in it could damage any file, kept or not |

### What was tested

On 26 December 2026, with rclone 1.76.1, local folders, and a local server standing in for Google
that could be switched off. No Google account was used.

| Test | Result |
| --- | --- |
| Plain mount: read a file, go offline, read it again once the listing has expired | Fails, although the file is in the buffer |
| Union, kept side writable: edit a kept file offline | Recorded as uploaded (`Dirty: false`) although Google never got it. When Google's copy also changed, the edit disappeared from the mount |
| Union, kept side writable: edit a kept file online | Only the kept side was updated when checked 4 seconds later |
| Union, kept side read-only | Renaming failed, a deleted file came back, and one edit failed its check and removed the cloud's copy until it could be retried |
| Google Drive with no connection, joined in a union | rclone doesn't start unless the drive's root folder ID is set in advance |
| Another app reads a file through the mount | `ATime` in rclone's record moves, and Linux reports the open. Listing the folder does neither |
| `rclone copyto` killed part-way | Leaves only a `.partial` file, and the next run finishes with identical contents |
| `rclone copyto` when the server is killed part-way | Reports an error and leaves no file |

The second row is why approach 2 is ruled out: SKDrive would say a file was on Google when it
was not.

## How it works

### The kept folder

- It is on the same drive as rclone's buffer, but outside it. Settings shows where it is and how
  much it holds. It can't be moved from there yet.
- Inside, each drive has a folder with the same names and layout as Google, so it can be used in
  any file explorer.
- SKDrive leaves at least 20 GB free on that drive, the same as the buffer. The size of the whole
  choice is checked before any download starts, and SKDrive says how much room is missing.
- If that drive is not connected, kept files show **Unavailable**. Nothing is treated as deleted,
  changed or uploaded until it is back.

### Keeping a copy

1. Save the choice.
2. If the file is waiting or uploading in the buffer, wait until it is on Google.
3. Download with `rclone copyto` straight from Google, not through the buffer. rclone writes a
   `.partial` file, checks it, then renames it. A file just uploaded from this PC is copied from
   the buffer instead, so it isn't downloaded again, and its checksum is compared with Google's.
4. Record the size, modified time and checksum that Google had. This is the **base**.
5. Only now does the list say it is kept. Until then it says what is still happening.

Google Docs, Sheets and Slides have no ordinary file to keep, so the choices are not offered for
them.

### Staying in step

The background program compares three things: the base, the kept copy and Google. It does so when
it starts, when a kept copy is saved, when an upload finishes, and every 15 minutes. When online,
opening a kept file in SKDrive checks it first, for 2 seconds at most.

| Kept copy | Google | What happens |
| --- | --- | --- |
| Unchanged | Unchanged | Nothing |
| Unchanged | Changed | The kept copy is downloaded again and replaced in one step |
| Changed | Unchanged | rclone uploads it straight to Google, and SKDrive checks that Google then has the same checksum |
| Changed | Changed | **Both are kept.** Google's keeps the name. This PC's is uploaded beside it as `Name (from this PC, 26 Dec 2026 14.05).ext`, and a notification says so |
| Changed | Deleted | This PC's is uploaded again under the same name, and a notification says so |
| Unchanged | Deleted or moved | The kept copy goes to this PC's bin |
| Missing | Any | It is downloaded again. Deleting from the kept folder never deletes from Google |

- A changed kept copy shows **Sending your edit** until Google has the same checksum. The base is
  updated only then.
- If Google can't be reached, the state of Google is unknown. It is never read as deleted.
- Google is checked again just before a changed copy is sent. A change made in the seconds between
  could still be replaced, and Google keeps the earlier version in its version history.
- Renaming, moving or deleting in SKDrive does the same to the kept copy and its choice. Renaming
  in the kept folder itself is not followed: the old name is downloaded again, and the new file is
  left alone and pointed out.
- After a delete in SKDrive, the kept copy goes to this PC's bin even if it had an edit that wasn't sent, so that edit
  can't put the file back on Google. If the background program is off at the time, an edited copy
  is uploaded again when it starts, as in the table.

### The 30 days

An open in any app counts, in either place:

- **Google folder:** `ATime` in rclone's record of the file, which SKDrive already reads.
- **Kept folder:** Linux reports each open (inotify).

SKDrive's own reads don't count. A file explorer making a thumbnail may count, which only keeps
the file longer.

If the background program was off for over an hour while the mount was running, opens could have
been missed. SKDrive can't tell, so the 30 days start again for those files. Time with the PC off
doesn't matter, because nothing could be opened. If the clock has jumped backwards, or forwards by
more than 30 days since the last check, the 30 days also start again.

In a folder, each file has its own 30 days, and one that is opened again later is kept again.

### Clearing a copy

A kept copy is removed only when all of these are true at that moment:

1. The choice is Cloud only or Automatic, or its 30 days are over.
2. The kept copy matches its base.
3. rclone has no waiting or unknown record of the file.
4. Google has been asked directly and still has the file: the same version as the base, or a newer one.
5. No app has the kept copy open.

Otherwise it stays, and SKDrive tries again later. Files in the buffer are never cleared by SKDrive.

### After a crash or power cut

- Choices, bases and opens are saved by writing a new file, flushing it and renaming it into place.
- A `.partial` file is never opened or offered. The download starts again.
- On starting, every kept copy is compared as above. One whose base was not saved counts as
  changed on this PC, so the worst result is an extra copy, never a lost one.
- If the saved choices can't be read, they are set aside and reported, and nothing is cleared.

### If the background program is off

Kept files still open. They are not refreshed, edits to them are not sent, and nothing is cleared.
The window says so, and Exit in the top bar menu says so when an edit is waiting.

## Changed while building

- **A changed kept copy goes straight to Google**, not through the Google folder. Copying it there could be cut
  short and leave half a file to be uploaded. Going direct, Google keeps the old version until all of the new one has
  arrived. The price: it doesn't show in Transfers, and there is no Uploaded notification for it.
- **Clearing accepts a newer version on Google.** The approved rule asked for the same checksum, so a copy that Google had
  since replaced would first have been downloaded again, only to be cleared.
- **Files that apps make while working**, such as lock files, never get the policy for new files.
- **A clash is checked again after a minute**, so the second copy in a kept folder is kept soon too.

## Not built yet

- Moving the kept folder from Settings.
- Downloads for the kept folder in Transfers. The Storage column shows them.
- OneDrive. It isn't offered, because SKDrive doesn't support OneDrive yet.

## Drives

- **Google Drive:** all four choices.
- **OneDrive:** Keep on this PC and Automatic only, until its upload state can be read.
- **Shared folders:** all four choices. A changed copy is uploaded for everyone, as saving in the
  Google folder does now.
- **[Shared with me](../interface/design-interface.md#shared-with-me):** none, because SKDrive only reads it. An edited copy
  could never be sent back.

## How it will be checked

- Every row of the table under Staying in step, for a file and a folder.
- The program killed during each step of keeping, refreshing, sending and clearing.
- Offline: open, edit, restart the background program, reconnect, and compare the contents.
- Policy for new files: each setting, a folder with its own choice, an edit of an old file, and a
  file added from another device.
- Cloud only chosen while a file is waiting, uploading, and interrupted part-way.
- A full drive, and the drive holding the kept folder disconnected.
- The 30 days, with a clock the test controls.
- Then the same with files made for the test, in a folder made for the test on Google Drive. Never
  in a shared folder.

## What was checked

On 26 December 2026:

- **With a local folder standing in for Google:** every row under Staying in step, being offline, a drive without
  room, a missing kept drive, the 30 days, and renaming.
- **Force-stopped 14 times at different moments** while keeping, sending and clearing 40 files that were being changed on
  both sides. No version was lost, and everything matched afterwards. Three runs.
- **On Google Drive, in a folder made for it:** keeping, editing, a clash, Cloud only and keeping again. Every file's
  contents were compared.
- **In the window, on a hidden display:** the menu, the column, the details panel, Settings, and a lost drive.

## Not checked yet

- A power cut. The background program was force-stopped at many moments instead.
- A file deleted on Google itself. This was tested only with a local folder standing in for it.
- Google Docs, Sheets and Slides in a kept folder.
- The folder shortcut check with a real shortcut. It was tested with made-up answers in the form rclone's manual gives.
- The 30 days on a real clock. The tests move the clock themselves.
- How long a large kept folder takes to compare every 15 minutes, and whether Google limits it.

Source: CJB knowledge `db0bff35-bfc6-40e7-b681-0370d28d895d`, revision 4.

---

*Last updated: 27 December 2026. Author(s): ShinkuKira21.*
*This document is a design.*
