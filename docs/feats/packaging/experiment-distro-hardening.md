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

### Debian 13 (27 December 2026)

Tested the public `master` (`fd96067`) on Debian 13.7: GNOME 48 in full, KDE Plasma and Xfce
briefly. The public `master` does not yet have the fix that shows Finishing until the engine's
second look, so it says On Google on the first look.

**Verdict: works with changes on GNOME and KDE Plasma. On Xfce it does not start at sign-in
without a code change. It does not work from the README alone.** No file was shown as On Google
before the stand-in folder held all of it (compared by checksum).

| Part | Result | Evidence | Cause and proposed fix |
| --- | --- | --- | --- |
| 1. Install by the README | **Fail** | `cargo`, `curl`, `pkg-config` and the GLib, GTK and WebKitGTK development files were missing, one build error at a time. The WebKitGTK runtime is already installed, so a reader may think that need is met | The README names no packages. List them |
| 2. Uploads, with the README's mount command | **Fail** | With no `--vfs-cache-mode`, a running upload (8 of 12 MB arrived) showed **Nothing waiting** and **No uploads waiting** | rclone then keeps no records (`engine/src/engine.rs:43` reads that as nothing buffered). The README must give `--vfs-cache-mode full` (`writes` was not tried). `parse_unit` (`engine/src/mounts.rs:158`) should report a mount without a write cache as a problem, so its files say Unknown |
| 2. Uploads, with a write cache | Pass | Waiting, then On Google, for one file, several, spaces and accents, an empty file, a failing destination, a rewrite part-way, rclone killed part-way and a reboot part-way. With rclone 1.76.1: Waiting, Uploading with a percentage, On Google | |
| 2. Percentages, as the README links | **Fail** with Debian's rclone 1.60.1 | The added file stops the mount from starting: `Failed to start remote control: ... unknown port`. SKDrive said the drive can't be reached | 1.60.1 can't listen on a Unix socket; rclone's changelog adds that to its servers in 1.61.0. State a minimum rclone version beside the file, and test which one it is |
| 3. Window | Pass | Browse, open a text file, open a terminal, rename and delete (both matched the stand-in), download, all four storage choices, new files kept | |
| 4. Notifications, icon and panel | Pass after one added package | Notifications work. Without the extension there is no icon and nothing says why. With it: icon, upload animation, panel, menu, Open and Exit | Debian ships it as `gnome-shell-extension-status-icons`, and it needs enabling and a new sign-in |
| 5. Restart | Pass on GNOME and KDE, **fail** on Xfce | On Xfce the service stayed inactive after sign-in although `install.sh` said it would start. The window said Unknown, and **Turn it on** started it | `graphical-session.target` is never active on Xfce, and the service is only `WantedBy` it (`background/skdrive-background.service:13`). Add a fallback, for example an XDG autostart entry that starts the unit if it is enabled |
| 6. Update and remove | Pass for the background program, **fail** for an open window | One copy after reinstalling; an update kept it off after it was turned off in Settings; `--remove` stopped it. A window that was open kept running. Records and kept files stay | `src-tauri/install.sh:15` only deletes files. Close the window, or say to |

| Desktop | Window | Notifications | Top bar icon | Starts at sign-in |
| --- | --- | --- | --- | --- |
| GNOME | Pass | Pass | Pass with the extension | Pass |
| KDE Plasma | Pass | Pass (the "uploading" one was seen) | Pass | Pass |
| Xfce | Pass | Pass | **Not visible**: the panel lists it as known but did not draw it, cause not found | **Fail** |

#### Packages

| For | Debian 13 |
| --- | --- |
| Building | `build-essential git curl pkg-config libwebkit2gtk-4.1-dev` (which brings the GTK and GLib development files). The test image already had `build-essential` and `git` |
| Rust | From [rustup](https://rustup.rs). Debian's `rustc` 1.85.1 can't build the locked dependencies, some of which need at least 1.97, so a `.deb` can't be built with Debian's own Rust |
| Running | `rclone` and `fuse3`. Percentages need a newer rclone than Debian's |
| GNOME icon | `gnome-shell-extension-status-icons` |

#### README changes needed

1. List the packages above for Debian, and say that Rust must be recent.
2. Give a whole example of the mount service, with `--vfs-cache-mode full`, `[Install]`
   `WantedBy=default.target` and the command that enables it. Say that without a write cache
   SKDrive can't follow uploads.
3. Say which rclone version percentages need.
4. Name the GNOME extension's package and how to enable it.
5. Say that kept files need more than 20 GB free. With less, SKDrive says there is no room.
6. Say to close the window before `--remove`, and what stays behind.
7. Until it is fixed, say that Xfce does not start the background program at sign-in.

#### How it was tested, and what was not

The stand-in for Google was an rclone remote of type `local` on an ordinary folder, slowed with
`--bwlimit` so that states could be seen. The virtual machine started from a copy of a clean system
disk. Settings left over from the machine it was copied from were removed, and its partition was
grown from 20 GB to 36 GB so that SKDrive had room to keep files.

Not tested: Google sign-in, real Google errors, quotas, Google Docs, shortcuts and the delete
check for them; more than one drive; a buffer on a second disk; opening a file that no app
handles; files changed on the website or another device; the 30 days running out; the finished
notification on KDE; clicking the panel and menu on Xfce; the status icons package without the
other GNOME extensions installed; Fedora and Ubuntu.

---

*Last updated: 27 December 2026. Author(s): ShinkuKira21.*
*This document is a record.*
