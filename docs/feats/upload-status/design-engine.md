# Upload-status engine

**Status:** Approved on 25 December 2026.

A Rust library, `skdrive-engine`, with no window. It finds the Google Drive mounts, says
whether each buffered file is waiting, on Google or unknown, and notices when an upload
finishes. It only reads rclone's buffer. It never changes, moves or deletes a user's file.

What each state means is in [design-upload-status.md](design-upload-status.md). Live progress
is a separate piece of work: this engine reports `Waiting` until the upload has finished.

## What rclone does

Tested with rclone 1.76.1 on a sandbox mount of a local folder, not on Google Drive.

| Event | `Dirty` | `Fingerprint` |
| --- | --- | --- |
| New file: being written, waiting or uploading | `true` | Empty |
| Upload finished, including an empty file | `false` | Set |
| Uploaded file edited | `true` | Old one stays |
| Upload failed, rclone will retry | `true` | Empty |
| rclone killed during an edit, then restarted | `true`, then `false` after the upload | Set |
| Renamed while waiting | The record moves to the new path | |
| Deleted while waiting | The record goes | |
| Deleted while an app still has it open | `false` | Empty, and the contents are gone |

Five things can mislead a reader:

1. **Records are rewritten in place.** A reader can catch one empty. It happened once in
   6,053 reads in a stress test.
2. **An edit is marked just after its first bytes are written.** For a moment, a file being
   edited still looks uploaded.
3. **Records are not flushed to disk.** After a power cut, one can be old, empty or missing.
4. **`Size` is 0 until a new file is closed.**
5. **A file deleted while it is still open leaves a blank record behind.** It can also happen to one deleted
   just after it was written. Seen on a real drive on 26 December 2026.

## Rules

| # | Rule | Why |
| --- | --- | --- |
| 1 | `Dirty: true` is always `Waiting`. `Dirty: false` with a fingerprint is `OnGoogle`. Anything else is `Unknown` | An old fingerprint stays during an edit |
| 2 | An unreadable record is read again after 50 ms, up to three times, before it is `Unknown` | Trap 1 |
| 3 | An upload is announced only when two scans in a row, at least 2 seconds apart, say `OnGoogle` | Trap 2 |
| 4 | A file already being followed stays followed while its record is `Unknown` | One bad read must not lose a file |
| 5 | A file first seen as `Unknown` is followed too | Otherwise its upload is never announced |
| 6 | A followed file whose record disappears is `Unconfirmed`, never `OnGoogle`. One never seen `Waiting` is dropped without a word | It may have been renamed, deleted, or uploaded and cleared. A record that was only ever unclear was never known to be an upload |
| 7 | If the buffer folder can't be read, or is missing while files are being followed, the scan fails and nothing changes | The drive holding the buffer may not be connected |
| 8 | Saved state is written to a new file, flushed, renamed into place, and its folder flushed | A forced shutdown can happen at any moment |
| 9 | Saved state that can't be read is kept under another name and reported, not silently replaced | Followed files would be forgotten without a word |
| 10 | A record is ignored when it is readable, `Dirty: false`, has no fingerprint, hasn't changed for a minute, and the buffer doesn't hold the file's contents. Any doubt keeps it `Unknown` | Trap 5. There is nothing on this PC to upload |
| 11 | A followed file whose record says `OnGoogle`, but which rule 3 hasn't settled yet, is reported as `Finishing` | Otherwise it is in no list for a few seconds, or is called On Google too early |
| 12 | A connected mount whose records folder doesn't exist fails the scan, and none of its kept copies are cleared | rclone makes the folder before it connects, so the records are somewhere else. An `alias` remote keeps them under the name of the remote it points to. Found on 27 December 2026 |

## Worked examples

Each line is a series of scans of one file, and what the engine announces.

| Scans | Announced |
| --- | --- |
| `Waiting`, `OnGoogle`, `OnGoogle` | On Google, once, at the third scan |
| `Waiting`, `OnGoogle` | Nothing yet. The file is `Finishing` until the next scan |
| `Waiting`, `OnGoogle`, `Waiting` | Nothing. It was edited, so it is still followed |
| `Waiting`, `Unknown`, `OnGoogle`, `OnGoogle` | On Google, once |
| `Unknown`, `OnGoogle`, `OnGoogle` | On Google, once |
| `OnGoogle`, `OnGoogle` | Nothing. It was already there |
| `Waiting`, record gone | Unconfirmed, once |
| `Unknown`, record gone or ignored | Nothing |
| `Waiting`, buffer folder missing, `OnGoogle`, `OnGoogle` | An error for the second scan, then On Google, once |
| `Waiting`, SKDrive closed, `OnGoogle`, `OnGoogle` | On Google, once, after it is opened again |

## Finding the mounts

The engine reads the systemd user services named `gdrive-*.service` and takes the remote, the
folder and `--cache-dir` from the `rclone mount` command. It must handle quoted paths with
spaces, commands split over lines, and the `%h` and `%t` shortcuts. A service it can't
understand is reported, not guessed at or skipped in silence. Whether a folder is connected
comes from `/proc/self/mounts`.

The command must also have `--vfs-cache-mode full` or `writes`. Without one, rclone sends new files straight
to Google and keeps no record of them, so a running upload would look like nothing waiting. Such a mount is
reported, and the reason says what to add. Found on Debian 13, on 27 December 2026.

### Shared with me

A service with `--drive-shared-with-me` shows [Shared with me](../interface/design-interface.md#shared-with-me).

- rclone adds a suffix to the remote's name in its buffer folders when a command changes the remote's settings. The suffix is
  the first 5 characters of the URL-safe base64 of the MD5 of those settings. For this option alone they are
  `shared_with_me='true'`, so the records are in `vfsMeta/gdrive{ysOIc}`. Checked with rclone 1.76.1. If another version
  names it differently, the engine finds no records and says so.
- Another `--drive-` option would change the suffix, so beside this one it is refused.
- `--read-only` is required.
- Every question SKDrive asks Google itself is given the same option. Without it, rclone would look in My Drive.

## Known limits

- **Finished and cleared while SKDrive was closed.** rclone clears an uploaded file from the
  buffer after about an hour unopened. If that happens before SKDrive is opened again, the
  file is `Unconfirmed`. Asking Google directly would settle it, and is left for later work.
- **Written and uploaded entirely while SKDrive was closed.** It shows as `OnGoogle` while its
  record lasts, but is not announced.
- **Renamed while waiting.** The old name is `Unconfirmed` and the new name is followed.
- **After a power cut**, rclone's own record can be out of date. The engine can't detect that.

## Rejected

Comparing the buffered file's modified time with the record's, to catch trap 2. Seven of nine
real records differed by more than an hour, so files that were safe would look unsafe.

## The existing draft

An uncommitted draft compiles and passes its 11 tests, all on records written by hand. It
follows rules 1, 4 and 6, and part of rule 8. It breaks rules 2, 3, 5, 7 and 9, and it misreads
quoted paths, `%h` and commands split over lines. The parts that work will be kept.

## How it will be checked

- A unit test for each rule and each worked example.
- A sandbox test with a real rclone and local folders: write, rename, edit, failed upload, and
  rclone killed part-way.
- The process killed repeatedly while saving, with the saved state readable every time.
- One real 60 MB file made for the test, in a folder made for the test on Google Drive, going
  from waiting to on Google. Its contents are read back from Google and compared.

Source: CJB knowledge `760d8fcb-ebe5-43c4-88c6-272b9373c5e8`, revision 1, and
CJB knowledge `0531a73e-c731-4222-94f7-384e2ee2fbd0`, revision 1.

---

*Last updated: 27 December 2026. Author(s): ShinkuKira21.*
*This document is a design.*
