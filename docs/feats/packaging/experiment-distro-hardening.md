# Experiment: does SKDrive install and work on other Linux systems?

[Back to features](../README.md)

**Status:** Proposed. Preparation and the first system can start; the results decide how SKDrive is
packaged.

## Question

SKDrive has only been built, installed and used on one Arch Linux PC. Can someone with an ordinary
Debian, Fedora or Ubuntu desktop follow the README and end up with a working SKDrive?

**Expected:** no, not from the README alone. It names Rust, WebKitGTK and rclone, but not the
packages a build needs, and an older rclone or GNOME may behave differently.

## Systems

One at a time, in this order. Each is a copy of a clean virtual machine, taken before any developer
tools were installed.

| Order | System | Why |
| --- | --- | --- |
| 1 | Debian 13 (GNOME, with KDE Plasma and Xfce) | Oldest packages, and three desktops in one |
| 2 | Fedora 45 (GNOME) | New packages, and SELinux |
| 3 | Ubuntu 26.04 (GNOME) | The most common desktop, with its own top bar icons |

## What is tested

1. **Install by the README, word for word**, from a clone of the public repository. Every missing
   package, unclear step and error is written down before it is worked around.
2. **Uploads.** Waiting, uploading and On Google appear in the right order, and nothing says On
   Google before the file is there.
3. **Window.** Browse, open, rename, delete, and each storage choice.
4. **Notifications, top bar icon and panel**, or what the person sees where a desktop has no place
   for the icon.
5. **Restart.** The background program starts by itself at sign-in.
6. **Update and remove.** Installing again leaves one copy running, an update keeps it off if it was
   turned off, and `--remove` leaves nothing running.

## Stand-in for Google

No Google account is used. rclone mounts an ordinary folder inside the virtual machine, in a
service named as the README asks. This does not test Google sign-in, real Google errors or shortcuts,
and the results must say so.

## Limits

- One virtual machine at a time, with at most 8 GB of memory and 4 processors.
- At most 40 GB of disk for each copy, and 80 GB in all.
- Test files are made for the test, at most 1 GB in all.
- The original virtual machines and their snapshots are never started or changed.
- Each test machine is new and uses a copy of the clean system disk only. It has no shared folders and
  no disk that another machine uses.

## What decides it

- **Works:** all six parts pass, using only steps written in the README.
- **Works with changes:** all six pass after changes, and each change is listed.
- **Doesn't work:** any part cannot be made to pass. The cause is recorded.

A file shown as On Google before it is there fails the system, whatever else works.

## Results

None yet.

---

*Last updated: 27 December 2026. Author(s): ShinkuKira21.*
*This document is a record.*
