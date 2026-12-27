<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/logo-on-dark.svg">
  <img src="docs/images/logo-on-light.svg" alt="SKDrive: a penguin on a cloud, holding a folder with a gold phoenix" width="520">
</picture>

### Know when your files are really on Google Drive

A Linux desktop app that shows what is waiting, what is uploading and what has arrived.

[What works](#what-works-today) · [Try it](#try-it) · [Roadmap](docs/roadmaps/roadmap.md) · [Documentation](docs/README.md)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/window-dark.png">
  <img src="docs/images/window-light.png" alt="The SKDrive window. One file is uploading at 31%, one is waiting and two are on Google. The details panel offers four choices of where to keep a file." width="860">
</picture>

<sub>The real window, with sample files on a test drive.</sub>

</div>

## Why SKDrive?

Copy a file into a mounted Google Drive folder and a Linux file manager can say it is done when
the file has only reached a buffer on your PC. The upload can take hours more, so it is easy to
delete an original too early.

SKDrive shows where each file really is:

| It says | It means | Delete the original? |
| --- | --- | --- |
| **Waiting** | Only on this PC | No |
| **Uploading** | On its way, with the percentage and time left when they are known | No |
| **On Google** | rclone has recorded a finished upload | Yes |
| **Nothing waiting** | No upload is waiting, but SKDrive has no record of one either | Check on Google first |
| **Unknown** | SKDrive can't tell | No |

When in doubt it says Unknown. That is the first of its
[file safety rules](docs/philosophies/philosophy-file-safety.md).

## What works today

SKDrive is **in development**. It is being built for Arch Linux with GNOME first, and has no
packaged installer or first-time setup yet.

- Browse your mounted drives, with the upload state beside every file
- See files added on Google's website or another device, even before the mounted folder shows them
- Open files in their usual app, or a folder in your file manager, a terminal or VS Code
- Download, rename and delete. Delete always asks first, and refuses a folder that is, or contains, a
  shortcut to a folder kept somewhere else
- Choose where each file or folder is kept: always on this PC, on this PC for 30 days, automatic, or cloud only
- See every upload in one list
- Get a notification when uploads finish, however the files were copied
- See a phoenix in the top bar that changes while files upload (GNOME needs its Status Icons extension)
- Use a light or dark theme

**New files use disk space.** Unless you change it, a file you copy into a Google folder is also kept on
this PC, in a folder named `SKDrive Kept`, so it opens without the internet. To change that, use
**Settings > Policy for new files**. SKDrive leaves at least 20 GB free on that disk.

Next on the [roadmap](docs/roadmaps/roadmap.md): a queue for moves and renames.

## Try it

### 1. Install SKDrive

Download it from the [latest release](https://github.com/ShinkuKira21/SKDrive/releases/latest). It is for 64-bit Intel
and AMD PCs.

- **Debian 12 and later, Ubuntu 24.04 and later:** get the `.deb`, then run this in the folder it is in:

  ```bash
  sudo apt install ./skdrive_*_amd64.deb
  ```

- **Fedora, Arch and others:** get the `.tar.gz` or the `.zip`, unpack it, then run this in the unpacked folder. It
  installs for you only:

  ```bash
  sh install.sh
  ```

This installs the window, and the background program that tracks uploads and sends the notifications. You can also
[build it yourself](#build-it-yourself).

### 2. Mount Google Drive

Already have an rclone mount? It must be a systemd user service named `gdrive-NAME.service`, and its command
must have `--cache-dir` and `--vfs-cache-mode full`. Otherwise SKDrive can't follow its uploads, and lists it
under **Drives SKDrive can't use**. The command must name the Google Drive remote itself: with an `alias` of
it, every file says Unknown.

If you don't, connect rclone to Google Drive first:

1. Install rclone from your system's packages, or from [rclone.org](https://rclone.org/downloads/).
2. [Make your own Google client ID](https://rclone.org/drive/#making-your-own-client-id). It is free. rclone's shared one
   is being retired during 2026, so new drives need their own. Don't skip the step that publishes the app.
3. Start rclone's questions:

   ```bash
   rclone config
   ```

   Choose **New remote**, name it `gdrive`, and pick **Google Drive** as the storage. Paste in your client ID and secret,
   and choose full access. Leave the rest as it is. Your browser then opens, so you can sign in to Google.

Never share `rclone.conf`, the file where rclone keeps this. It gives access to your drive.

Next, make the folder for your drive:

```bash
mkdir -p ~/GoogleDrive ~/.config/systemd/user
```

Save this as `~/.config/systemd/user/gdrive-personal.service`:

```ini
[Unit]
Description=Google Drive

[Service]
Type=notify
ExecStartPre=-/usr/bin/fusermount3 -uz %h/GoogleDrive
ExecStart=/usr/bin/rclone mount gdrive: %h/GoogleDrive --cache-dir %h/.cache/skdrive-rclone --vfs-cache-mode full
Restart=on-failure
RestartSec=10

[Install]
WantedBy=default.target
```

The `ExecStartPre` line lets the drive start again if rclone was ever stopped by force.

Start it now, and at every sign-in:

```bash
systemctl --user enable --now gdrive-personal.service
```

If you add `--vfs-write-back`, keep it at 5 seconds or longer. With less, small new files can upload before
SKDrive notices them, and then they aren't kept on this PC.

### Optional extras

#### Shared with me

What other people have shared with you can be a drive of its own, for looking, opening and downloading. SKDrive never
changes anything in it. Make its folder:

```bash
mkdir -p ~/"Shared with me"
```

Save this as `~/.config/systemd/user/gdrive-shared.service`:

```ini
[Unit]
Description=Google Drive: Shared with me

[Service]
Type=notify
ExecStartPre=-/usr/bin/fusermount3 -uz "%h/Shared with me"
ExecStart=/usr/bin/rclone mount gdrive: "%h/Shared with me" --drive-shared-with-me --read-only --cache-dir %h/.cache/skdrive-rclone-shared --vfs-cache-mode full
Restart=on-failure
RestartSec=10

[Install]
WantedBy=default.target
```

Then start it:

```bash
systemctl --user enable --now gdrive-shared.service
```

Keep `--read-only`. SKDrive doesn't use the drive without it.

#### Icon and percentages

- **The top bar icon on GNOME** needs an extension. Install it, sign out and in again, then turn on
  **Status Icons** in the Extensions app. Other desktops may show the icon by themselves.

  ```bash
  # Fedora
  sudo dnf install gnome-shell-extension-status-icons gnome-extensions-app
  # Debian
  sudo apt install gnome-shell-extension-status-icons
  ```

- **Upload percentages** need [one small extra file](docs/feats/upload-status/design-live-progress.md#turning-it-on)
  beside each mount service, and a recent rclone. Fedora 45's 1.76.1 works. Don't add the file with Debian 13's
  1.60.1, because the drive then won't start.

### Remove it

If you installed the `.deb`:

```bash
sudo apt remove skdrive
```

Otherwise, in the unpacked folder:

```bash
sh install.sh --remove
```

This also closes the window. Your drives, the files in `SKDrive Kept` and SKDrive's records in
`~/.local/state/skdrive` stay.

### Build it yourself

Tested on Debian 13 and Fedora 45. First install what it needs.

**Fedora 45**

```bash
sudo dnf install git cargo webkit2gtk4.1-devel rclone
```

**Debian 13**

```bash
sudo apt install build-essential git curl pkg-config libwebkit2gtk-4.1-dev rclone fuse3
```

Debian's own Rust is too old, so also install the current one from [rustup.rs](https://rustup.rs), then open a
new terminal.

**Other systems** need a current Rust, the WebKitGTK 4.1 development files and [rclone](https://rclone.org).

Then get the source, and install the background program and the window for your user only:

```bash
git clone https://github.com/ShinkuKira21/SKDrive.git
cd SKDrive
background/install.sh
src-tauri/install.sh
```

Each has `--remove` to undo it. Without the background program the window still browses, but every file says Unknown
and new files aren't kept.

## Working on SKDrive

Run the window without installing it:

```bash
cargo run --release -p skdrive
```

After changing the styles, run `npm install` once and then `npm run css`. Start with the
[working protocol](docs/working-protocol.md), or [AGENT.md](AGENT.md) if you are an automated agent.

---

<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="ui/phoenix-idle-dark.svg">
  <img src="ui/phoenix-idle-light.svg" alt="The SKDrive phoenix" width="88">
</picture>

**SKDrive**

Built with Rust and [Tauri](https://tauri.app), on top of [rclone](https://rclone.org).<br>
Licensed under [Apache 2.0](LICENSE).

</div>
