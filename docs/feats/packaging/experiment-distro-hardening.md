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
other GNOME extensions installed; Ubuntu (Fedora is below).

### Fedora 45 (27 December 2026)

Tested the same public `master` (`fd96067`) on Fedora 45 Workstation: GNOME 51.1 on Wayland,
SELinux enforcing. No other desktop was installed. The public `master` has the same README as in
the Debian test, so its faults were expected to repeat.

**Verdict: works with changes. It does not work from the README alone.** It needs fewer changes
than Debian, and has one new fault: Open in Terminal opens the home folder. No file was shown as
On Google before the stand-in folder held all of it.

| Part | Result | Evidence | Cause and proposed fix |
| --- | --- | --- | --- |
| 1. Install by the README | **Fail** | `cargo` was missing, then the GLib development files | As on Debian: the README names no packages. Two are enough here |
| 2. Uploads, with the README's mount command | **Fail** | With no `--vfs-cache-mode`, a running upload (2.6 of 6.3 MB arrived) showed **Nothing waiting** and **No uploads waiting** | As on Debian |
| 2. Uploads, with a write cache | Pass | Waiting, then On Google, for one file, several, spaces and accents, an empty file, a failing destination, a rewrite part-way, rclone killed part-way and a reboot part-way. Checksums matched | |
| 2. Percentages, as the README links | Pass | Fedora's rclone 1.76.1 made the socket, and SKDrive showed Uploading with a percentage | |
| 3. Window | **Fail** for Open in Terminal, otherwise pass | Browse, open a text file, rename and delete (both matched the stand-in), download, all four storage choices, new files kept or Cloud only. Open in Terminal opened Ptyxis in the home folder, not the folder shown | Ptyxis's app entry has `X-TerminalArgDir=--working-directory`, so `terminal_args` returns that flag alone (`src-tauri/src/apps.rs:191`) and never reaches its Ptyxis branch (line 196), which adds `--new-window`. Ptyxis ignores the folder without it; with it, the terminal opened in the right folder. Check for Ptyxis first, and add that entry line to the test |
| 4. Notifications, icon and panel | Pass after one added package | The finished notification, icon, panel, menu, Open and Exit. Without the extension there is no icon and nothing says why | Fedora ships it as `gnome-shell-extension-status-icons`, and it needs a new sign-in and enabling |
| 5. Restart | Pass | The background program and the icon came back at sign-in, and an interrupted upload finished | |
| 6. Update and remove | Pass for the background program, **fail** for an open window | An update kept it off after it was turned off in Settings; `--remove` stopped it. A window that was open kept running. The kept files stay | As on Debian |

| Desktop | Window | Notifications | Top bar icon | Starts at sign-in |
| --- | --- | --- | --- | --- |
| GNOME 51 | Pass except Open in Terminal | Pass | Pass with the extension | Pass |

**SELinux:** no denial named SKDrive, rclone or `fusermount`. The only denials were from the
sign-in screen (`gdm`), and they were there before SKDrive was installed.

#### Packages

| For | Fedora 45 |
| --- | --- |
| Building | `cargo webkit2gtk4.1-devel` (which bring `rust`, `gcc` and the GTK and GLib development files). The test image already had `git`, `curl` and `pkgconf-pkg-config` |
| Rust | Fedora's own 1.100.1 builds it. rustup is not needed |
| Running | `rclone`. Fedora's 1.76.1 works with percentages |
| GNOME icon | `gnome-shell-extension-status-icons` |

#### Compared with Debian 13

| | Debian 13 | Fedora 45 |
| --- | --- | --- |
| Packages to build | `build-essential git curl pkg-config libwebkit2gtk-4.1-dev` | `cargo webkit2gtk4.1-devel`, with `git curl pkgconf-pkg-config` if missing |
| Where Rust comes from | rustup | Fedora |
| Distribution's Rust | Too old (1.85.1) | New enough (1.100.1) |
| Distribution's rclone | 1.60.1: the percentages file stops the mount | 1.76.1: percentages work |
| README mount command | Nothing waiting during an upload | The same |
| Open in Terminal | Pass | **Fail** with Ptyxis |
| GNOME icon | Needs the extension | The same |
| Window left open by `--remove` | Yes | The same |

For Fedora, the README needs the package line above, the same whole mount example, the extension's
package and the note about closing the window. It needs no Rust or rclone version warning on
Fedora 45.

#### How it was tested, and what was not

As on Debian, with the same stand-in. The virtual machine started from a copy of a clean system
disk, grown from 30 GB to 36 GB. A leftover build folder setting and disk entry from the machine it
was copied from were removed. That image had all GNOME extensions switched off after a GNOME Shell
crash during its first setup; they were switched back on before the icon test. Fedora's Software app
installed system updates by itself during the run.

Not tested: what the Debian list above names, and on Fedora also the uploading notification and
icon animation, opening a folder in the file explorer, and desktops other than GNOME.

### Retest (27 December 2026)

Retested the fixes on the same two machines. Debian 13 started again from its clean image on
`50c3e7a`, then was reinstalled over the top from `179864d` for two checks. Fedora 45 started from
its clean image on `179864d`. Debian has GNOME 48, KDE Plasma and Xfce; Fedora has GNOME 51 only.

**Verdict: the install, upload-state, restart, terminal and removal fixes hold. Two faults remain.**
With the only drive refused, SKDrive still says No uploads waiting, and the icon is still missing on
Xfce. No file was lost, and none was shown as On Google before the stand-in had all of it.

#### Fixes

| Check | Before | After | Commit and system |
| --- | --- | --- | --- |
| Install by the README | Failed: no packages named | Pass, word for word | `50c3e7a` Debian, `179864d` Fedora |
| Mount with no cache mode, `off` or `minimal` | Nothing waiting during a running upload | **Partly fixed.** The drive is listed under Drives SKDrive can't use, and comes back with `full`. The status card still says Idle, No uploads waiting (the top bar panel too, on Debian) | `50c3e7a` Debian, `179864d` Fedora (window only) |
| Remote that is an alias | Nothing waiting and No uploads waiting during a running upload (found on `50c3e7a`) | Pass: Unknown, Can't check uploads, and the journal asks whether it is an alias | `179864d` both |
| Records folder on rclone 1.60.1 | Not checked | Pass: it exists as soon as a normal mount connects | `179864d` Debian |
| README's service, rclone killed with SIGKILL during an upload | Restart loop, directory already mounted (found on `50c3e7a`) | Pass: one restart, the upload finishes, checksums match | `179864d` both |
| README's service: states and reboot | Not in the README | Waiting, Finishing, On Google; mounts after a reboot and resumes | `50c3e7a` Debian, `179864d` Fedora |
| Open in Terminal with Ptyxis, closed and already open | Opened the home folder | Pass, with a space in the folder name | `179864d` Fedora |
| `src-tauri/install.sh --remove` | The open window stayed | Pass: closes it. During a slow download it removes nothing and says so | `50c3e7a` Debian, `179864d` Fedora |
| `background/install.sh --remove` | No autostart file yet | Pass: removes the autostart file too. Kept files stay | `50c3e7a` Debian, `179864d` Fedora |
| Xfce: starts at sign-in, stays off when turned off, quick sign out and in | Did not start | Pass: one copy, and it works in the new session | `50c3e7a` Debian |
| One copy after sign-in | | Pass on GNOME and KDE | `50c3e7a` Debian, `179864d` Fedora (GNOME) |
| Icon steps in the README, GNOME | | Pass on Debian. On Fedora the Extensions app is not installed, see below | `50c3e7a` Debian, `179864d` Fedora |
| Uploads, rename, delete, four storage choices | | Pass | `50c3e7a` Debian, `179864d` Fedora |

SELinux was enforcing on Fedora, with no denial naming SKDrive, rclone or `fusermount`.

#### Faults still open

- **No uploads waiting with no usable drive.** `drawTray()` in `ui/app.js` and the empty case in
  `background/src/bin/skdrive-menu/list.rs` treat no drives as nothing waiting. Proposed fix: when
  every drive is refused, say that uploads can't be checked. The main pane also says No drives
  found without pointing to the reason in Settings.
- **No icon on Xfce.** `dock()` in `background/src/tray.rs` sets no minimum size in
  `WM_NORMAL_HINTS`, so the panel's socket asks for 1 by 1 pixel and Xfce's tray treats the icon as
  invisible and moves it off screen. A test icon showed on the panel once it set the hint. Proposed
  fix: set the minimum width and height to the icon size.

#### Packages added by the README's line

| System | Added | Already on the image |
| --- | --- | --- |
| Debian 13 | `curl libwebkit2gtk-4.1-dev pkg-config rclone` | `build-essential git fuse3` |
| Fedora 45 | `cargo webkit2gtk4.1-devel rclone` (with `rust` and `gcc`) | `git-core pkgconf-pkg-config` |

#### README corrections

1. Fedora 45 has no Extensions app, and `gnome-shell-extension-status-icons` does not bring it. Add
   `sudo dnf install gnome-shell-extension-status-icons gnome-extensions-app`.
2. Give the Debian command for the icon too:
   `sudo apt install gnome-shell-extension-status-icons`. It brings the Extensions app.

#### Limitations

The stand-in was a `local` remote pointing at a folder, with `gdrive:%h/StandInGoogle` in place of
`gdrive:` in the README's service, so nothing was tested against Google. The alias case used an
`alias` remote. The Git bundle stood in for the GitHub address. The Xfce and KDE checks were not
repeated on `179864d`. Both test machines were deleted afterwards to free disk space.

#### After the retest

Fixed on `lanes/distro-hardening` on 27 December 2026, and checked on the development PC only:

- A drive that SKDrive can't use now counts as one that can't be checked. With no other drive, the window
  says Can't check uploads, and the panel says 1 drive can't be checked.
- The icon names its smallest size. A GTK 3 tray socket, the kind Xfce uses, asked for 1 by 1 pixel before and
  32 by 32 after. In a hidden GNOME it still docks and nothing crashed. It hasn't been seen on Xfce itself.
- The README has both corrections.

---

*Last updated: 27 December 2026. Author(s): ShinkuKira21.*
*This document is a record.*
