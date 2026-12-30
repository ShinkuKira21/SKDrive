# How the window gets upload states

**Status:** Approved by the maintainer on 25 December 2026. Built, and tested in a sandbox with a real
rclone and local folders, not yet on Google Drive.

The background program is the only one that opens the engine's saved state. The window shows what
that program sees, and never works out a state from the buffer itself. This design covers how the
two talk, and what the window shows when they can't. It also settles what to show for a file that
has no upload record.

## The link

- The background program listens on a private Unix socket, `$XDG_RUNTIME_DIR/skdrive/status.sock`.
  Only the signed-in user can open its folder. It is not on the network.
- It only talks, and never listens to requests. The window connects and reads. So nothing the window does, or
  gets wrong, can change what has been announced.
- Each message is one line of JSON.
- Closing the window only closes its connection. The background program carries on and still
  shows the notifications.

| Message | When | Holds |
| --- | --- | --- |
| Hello | On connecting | The version of the link |
| Files | On connecting, and when they change | Everything in one drive's buffer: path, size and state |
| Progress | While something is uploading or downloading | Percentage, speed, time left and failed tries, for each file that has them |
| Finished | On connecting, and when something in it changes | The last 200 files, each once with its newest result: on Google or not confirmed, and [whether it is still in the drive](#finished-files) |
| Downloaded | On connecting, and when something in it changes | The last 50 [downloads](#downloads) that ended |
| Checked | After every scan, about every 3 seconds | Which drives were read, and which couldn't be |
| Stop downloads | When downloads are [cancelled](design-cancel.md) in the panel | Which files, so a window that is downloading one stops. Not repeated to a new window |
| Kept | When one changes | One drive's storage choices, and what is happening to its kept copies. See [Keep choices](../keep-choices/design-keep-choices.md) |
| Place | When it changes | The kept folder, and the policy for new files |

A drive's files are always sent whole, never as a list of changes, so the window can't drift out of
step. A list of 5,000 files is about 500 KB, and is sent only when something in it changed.

## Rules

| # | Rule | Why |
| --- | --- | --- |
| 1 | With no "Checked" for 10 seconds, or no connection, every state becomes Unknown | An old "On Google" could be wrong by now |
| 2 | A drive that couldn't be read is Unknown, and the others carry on. One that SKDrive [can't use](design-engine.md) counts too | One bad drive must not hide the rest, and leaving it out would say that nothing is waiting |
| 3 | If the versions of the link differ, every state is Unknown, and the window says to restart SKDrive | After an update, one half can still be the old one |
| 4 | A window that reads too slowly is disconnected. It connects again and gets everything afresh | A stuck window must not hold up the scans or the notifications |
| 5 | If the background program isn't running, the window says so and offers to start it. It doesn't start it unasked | Someone may have turned it off |
| 6 | The window sends no notifications | There would be two |

Browsing doesn't need the link. The window finds the drives with the engine's own search, which only
reads. Without the link folders still open, and only the upload states are missing.

## Finishing

The engine waits for a second look before it calls an upload finished (its [rule 3](design-engine.md#rules)). For those few seconds
the file is **Finishing**: it stays in Transfers and in the top bar panel, below the files uploading, and still counts as
not on Google yet. The upload column says Finishing too, never On Google. Added on 27 December 2026, with version 3 of the link.

## Finished files

A finished upload stays in the list, but the file can be deleted, moved or renamed afterwards. A tick beside it would then say
that an original is safe to delete when it may be the only copy. So the background program looks in the mounted drive for each
finished file, and the list says what it found:

| Found | Shown | Tick |
| --- | --- | --- |
| The file is there | On Google, and when it finished | Yes |
| The drive says there is no such file | No longer in the drive | No |
| Not looked at yet, an error, no answer, or the drive isn't connected | Uploaded, and when, not checked since | No |

- A new entry is looked for straight away, and all of them again every minute. So a tick can be up to a minute out of date, or
  longer for a file deleted from another device, because rclone remembers a folder's contents for 5 minutes by default.
- An answer older than 3 minutes is not believed.
- Looking can hang when a drive has trouble. Each drive has its own thread for it, so scans, notifications and the other drives
  carry on.
- It only looks at names. It never opens or downloads a file.
- A path uploaded several times is listed once, with its newest result. An older "On Google" says nothing about a newer version.
- Each row names the file's drive and folder, because files in different folders often have the same name.

Asked for by the maintainer on 27 December 2026, with version 4 of the link.

## Downloads

The panel and Transfers also list files coming from a drive to this PC, whichever app reads them: SKDrive's own Download, the file
explorer, or an archive being unpacked. Asked for by the maintainer on 27 December 2026, with version 5 of the link, after a
124 MB download never appeared.

- rclone says which files it is reading from Google, and how far each is. A file with an upload on its way is never called a
  download.
- When the reading ends and rclone holds the whole file, it is listed as **Downloaded**, with the time. An app that read only
  part of a file, such as a video player, leaves nothing behind.
- SKDrive looks every 3 seconds, so a download shorter than that may never be listed. This also keeps out most of the pictures
  that a file explorer reads for its thumbnails.
- Downloaded never says that a file is on Google or safe to delete, and has no tick.
- The list of downloads isn't saved, so it starts empty when the background program does.
- Copies that SKDrive keeps on this PC don't go through the drive's folder. The Storage column shows those.

**Clear** in the panel, and [cancelling](design-cancel.md), ask over the socket for [storage choices](../keep-choices/design-keep-choices.md), because this link goes
one way. Clear names the newest entry shown, so anything that ends after that stays in the list.

## Files with no upload record

rclone keeps a record only while a file is in its buffer, and clears uploaded files after a while.
So most files in a real drive have no record, and the present wording would call nearly all of them
Unknown. A warning on every row hides the few that matter.

Proposed: when the drive lists a file and the buffer has no record of it, the upload column says
**Nothing waiting**, in the quiet style. The details panel says:

> No upload is waiting for this file. SKDrive has no record of it uploading, so check it on Google before deleting
> an original.

It is never called On Google, because of [file safety](../../philosophies/philosophy-file-safety.md)
rule 1. Unknown is kept for a record that can't be read, a drive that can't be checked, and OneDrive.

A file that has just been copied in can be listed before the next scan sees its record. So Nothing
waiting is shown only after two "Checked" messages have arrived since the folder was listed. Until
then the column says Checking.

A folder never says On Google, because SKDrive can't know that every file inside it has a record. It
says how many files are not on Google yet, or Unknown, or Nothing waiting.

## Worked examples

| What happens | Shown |
| --- | --- |
| Record says waiting, with progress at 40% | Uploading, 40% |
| Record says waiting, no progress | Waiting |
| Record says on Google, not yet seen twice | Finishing. The original is still to be kept |
| Record says on Google, seen twice | On Google |
| Listed, no record, one "Checked" since | Checking |
| Listed, no record, two "Checked" since | Nothing waiting |
| Background program killed while a row says On Google | Unknown, within 10 seconds |
| Background program starts again | The states come back without reopening the window |
| Window closed part-way through an upload | The notification still appears once |

## Rejected

- **The window reads the buffer itself.** Two programs would decide what is safe, and could disagree.
- **D-Bus.** It would work, but it is meant for short messages, not a 500 KB list. It would be no more
  private: programs you run yourself can read either one.
- **The background program writes a file for the window to read.** An old file looks the same as a
  current one, and it would be rewritten every few seconds during an upload.

## How it will be checked

- A unit test for each rule and each worked example.
- A sandbox test with a real rclone and local folders: a file copied in while its folder is open never
  says Nothing waiting before Waiting. The background program is killed and started again during
  an upload.
- A window that stops reading: the scans stay on time.
- The socket is private, checked from its permissions.

## Must hold

The [file safety rules](../../philosophies/philosophy-file-safety.md), above all rule 1.

---

*Last updated: 29 December 2026. Author(s): ShinkuKira21.*
*This document is a design.*
