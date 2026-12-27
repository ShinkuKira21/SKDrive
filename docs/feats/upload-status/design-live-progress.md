# Live upload progress

**Status:** Approved on 25 December 2026. Built, and tested in a sandbox and with one
150 MB upload to Google Drive.

Adds the percentage, speed and time left to files that are uploading. rclone gives these over
its remote control, on a private Unix socket. Progress is an extra: whether a file is on
Google is still decided only by the [upload-status engine](design-engine.md).

## What rclone does

Tested with rclone 1.76.1.

| Question | Result |
| --- | --- |
| Which files are uploading? | `vfs/queue` lists each waiting file, with `uploading` true or false |
| How far along? | `core/stats` lists each transfer with `size`, `bytes`, `speedAvg` and `eta` |
| Do the names match? | Yes, both use the path inside the mount, with spaces, accents and subfolders |
| Are downloads mixed in? | Yes, `core/stats` has both. `vfs/queue` has only uploads |
| What can the socket do without a password? | Only read: status, statistics, version and the queue. Listing files, running commands and reading the configuration are refused |
| Is it on the network? | No. rclone opened no network port |
| What does asking cost? | Less than a millisecond for both questions |

Five things can go wrong:

1. **A leftover socket stops the mount from starting.** If rclone is killed, its socket file
   stays, and the next start fails.
2. **A missing socket folder stops the mount from starting too.**
3. **100% comes before the end.** A file showed 100% while rclone was still uploading it.
4. **Speed and time left are missing or wrong at first.** They settle after a few seconds.
5. **Progress can go back to zero.** An edit or a failed upload starts the file again. After a
   failure rclone waits longer each time before retrying: 2, 4, then 8 seconds in the test.

## Turning it on

One small file is added beside each mount service. The service itself is not edited, so
deleting the added file undoes the change.

`gdrive-NAME.service.d/skdrive-progress.conf`:

```ini
[Service]
RuntimeDirectory=%N
RuntimeDirectoryMode=0700
Environment=RCLONE_RC=true RCLONE_RC_ADDR=unix://%t/%N/rclone.sock
```

- **It needs a recent rclone.** 1.76.1 works. With Debian 13's 1.60.1 the mount doesn't start at all, because
  that version can't listen on a Unix socket. Delete the file to undo it.
- systemd makes the folder before rclone starts and removes it when rclone stops, even when
  rclone is killed. That deals with problems 1 and 2.
- Only the signed-in user can open the folder, so no other user can reach the socket.
- It takes effect the next time the mount starts. Nobody has to restart a mount to get it. A
  restart sends an upload in progress back to the start, so SKDrive never restarts one itself.

## Rules

| # | Rule | Why |
| --- | --- | --- |
| 1 | Progress never changes a file's state to On Google. Only the buffer records do | Problem 3 |
| 2 | A file is `Uploading` only when its record says waiting and `vfs/queue` says `uploading` | Keeps downloads out |
| 3 | The percentage is worked out from `bytes` and `size`, and stops at 99 until the engine says On Google | Problem 3 |
| 4 | Speed and time left are left out until rclone gives a speed above zero | Problem 4 |
| 5 | The percentage may go down. It is shown as it is | Problem 5 |
| 6 | A file that has failed and is waiting to retry says so, with the number of tries | A stuck upload must not look normal |
| 7 | If the socket is missing, refuses, is slow or replies with something unclear, there is no progress and no error for the user. The states carry on | Progress is an extra |
| 8 | Each question has a limit of 1 second and 4 MB | A stuck rclone must not hold up the states |
| 9 | SKDrive asks only `vfs/queue` and `core/stats` | It has no need for anything else |
| 10 | A transfer with no destination, for a file with no upload on its way, is a [download](design-window-link.md#downloads). `core/stats` is asked every scan, and `vfs/queue` only while something is waiting | Downloads can start at any time |

## Worked examples

| Record | `vfs/queue` | `core/stats` | Shown |
| --- | --- | --- | --- |
| Waiting | Not uploading, 0 tries | Nothing | Waiting |
| Waiting | Uploading | 30 of 60 MB, 6 MB/s | Uploading, 50%, 5 seconds left |
| Waiting | Uploading | 1 of 60 MB, no speed | Uploading, 1% |
| Waiting | Uploading | 60 of 60 MB | Uploading, 99% |
| Waiting | Not uploading, 3 tries | Nothing | Waiting, failed 3 times, will retry |
| Waiting | Not in the list | A download with the same name | Waiting |
| Waiting | Socket missing | Socket missing | Waiting |
| On Google | Uploading | 60 of 60 MB | What the engine says, as it does now |
| On Google | Nothing | 30 of 60 MB, 6 MB/s, no destination | Downloading, 50%, 5 seconds left |

## Known limits

- Google Drive receives large files in pieces, so progress moves in steps of 8 MiB. A 150 MB
  file moved 5 or 6% at a time, and a file under 8 MiB may go from 0 to 99%.
- OneDrive mounts are not covered. Reading their states is checked first.
- rclone's reply may change in a later version. Rule 7 then leaves the progress out.

## How it will be checked

- A unit test for each rule and each worked example.
- A sandbox test with a real rclone: uploads with spaces, accents and the same name in two
  folders, a download at the same time, a failed upload, an edit part-way, rclone killed, and
  no socket.
- On the real mounts, only when nothing is waiting and the user agrees: each one starts,
  stops within 15 seconds, and its socket is private and not on the network.
- One file made for the test, in a folder made for the test on the user's own Google Drive.
  The progress must match its size, and the engine must still announce it once.

Source: CJB knowledge `4b760705-ad36-40c3-bace-6f8ff23eefb2`, revision 2, and CJB job
`95558195-cd56-4e87-9abd-7232b2bce3e6`.

---

*Last updated: 27 December 2026. Author(s): ShinkuKira21.*
*This document is a design.*
