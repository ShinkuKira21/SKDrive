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

You need:

- Rust, WebKitGTK 4.1 and [rclone](https://rclone.org)
- Google Drive already mounted with rclone, by a systemd user service named `gdrive-NAME.service`
  whose command looks like `rclone mount REMOTE: /your/folder --cache-dir /your/cache`. Leave
  `--vfs-write-back` at its usual 5 seconds or longer, or small new files can upload before SKDrive
  notices them, and then they aren't kept on this PC

Then, from a clone of this repository, install the background program. It tracks uploads and sends the
notifications:

```bash
background/install.sh
```

And add the window to your app menu:

```bash
src-tauri/install.sh
```

Both install for your user only, and `--remove` undoes either one. Without the background program
the window still browses, but every file says Unknown and new files aren't kept. Percentages need
[one small extra file](docs/feats/upload-status/design-live-progress.md#turning-it-on) beside each
mount service.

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
