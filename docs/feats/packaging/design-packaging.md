# Packaging

**Status:** Approved in outline by the maintainer on 27 December 2026: a `deploy.sh`, and a `.deb`, `.tar.gz` and
`.zip` on the latest GitHub release.

## What a release holds

| File | For | Installs for | Updates by |
| --- | --- | --- | --- |
| `skdrive_VERSION_amd64.deb` | Debian 12 and later, Ubuntu 24.04 and later | Everyone on the PC | Installing the newer `.deb` |
| `SKDrive-VERSION-linux-x86_64.tar.gz` | Other Linux systems, such as Fedora and Arch | You | Running its `install.sh` again |
| `SKDrive-VERSION-linux-x86_64.zip` | The same files, for people who prefer a zip | You | The same |
| `SHA256SUMS` | Checking a download | | |

Each has the window, the background program and the top bar panel, so one install brings all of SKDrive. Nothing is
compiled on the person's PC. The archives and the `.deb` include `SETUP.md`, which is made from the README's steps for
connecting Google Drive, so the two can't disagree. There is only a 64-bit Intel and AMD build.

## deploy.sh

`./deploy.sh` does these in order, and stops at the first that fails:

1. Checks that this is `master`, with nothing uncommitted, and exactly what GitHub's `master` has.
2. Checks that the version isn't already released from another commit. To release again, raise `version` in the main
   `Cargo.toml` first.
3. Copies that commit out of git and builds the copy, so nothing else on the PC can get in.
4. Installs the packages in clean copies of Debian 13 and Ubuntu 24.04, and checks that every program finds what it needs.
5. Asks, then checks step 1 again and publishes. The release is tagged `vVERSION` and marked as the latest.

`./deploy.sh --check` stops before step 5, publishes nothing, and works on any committed branch.

It builds inside Debian 12 with Docker. A program built on a newer system refuses to start on an older one, and a build
made on Arch Linux wouldn't run on Debian 13.

## The .deb

- Programs go in `/usr/bin`, and the service in `/usr/lib/systemd/user`.
- **First start.** `/usr/lib/skdrive/sign-in` turns the background program on the first time each person signs in, and
  for anyone signed in while it is installed. It remembers that in `~/.local/state/skdrive/set-up`, so someone who
  turns it off [in Settings](../interface/design-interface.md#running-in-the-background) isn't overruled by an update.
- **A copy from `install.sh`** in the person's home folder would hide this one, so `sign-in` removes that copy's own files,
  and keeps the choice of on or off. SKDrive's records and kept files aren't touched.
- Removing the package stops the background program and asks the window to close. Records, kept files and drives stay.

## Checked

On 27 December 2026, before the first release:

- The packages install, find every library and are removed cleanly in new Debian 13 and Ubuntu 24.04 containers.
- With a real systemd in a Debian 13 container: the first start, an update while on and while turned off, installing
  over an archive's copy, and removal. There was never more than one copy running.
- The window tests pass with the packaged programs on Arch Linux, except one that needs a button only debug builds have.
- `deploy.sh`'s refusals, and its publishing, against a stand-in for GitHub.

Not checked: the `.deb` on a real desktop, any of it on Fedora or Debian 12, and connecting to Google by the written steps.

## Not covered

- No package manager offers updates, because there is no repository for one. Each update is a download.
- The downloads aren't signed. `SHA256SUMS` finds a damaged download, not a forged release.
- Connecting Google Drive still needs a terminal. A first-time setup in the window would replace that.

---

*Last updated: 27 December 2026. Author(s): ShinkuKira21.*
*This document is a design.*
