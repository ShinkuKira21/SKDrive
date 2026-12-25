# SKDrive

A Linux desktop app that shows the truth about Google Drive uploads.

Linux file managers can say a copy into a Google Drive folder is done when the file has
only reached a buffer on the PC. The upload can take hours more, so it is easy to delete an
original too early. SKDrive is being built to show what is still waiting, what is uploading,
and what is really on Google.

**Status:** in development. The window can browse drives and show upload states. There is no
installer yet.

To build the window, with Rust and WebKitGTK 4.1 installed:

```bash
cargo run --release -p skdrive
```

It finds rclone mounts that run as systemd user services named `gdrive-*.service`. After changing
the styles, run `npm install` once and then `npm run css`.

- [Documentation](docs/README.md)
- [Roadmap](docs/roadmaps/roadmap.md)
- [File safety rules](docs/philosophies/philosophy-file-safety.md)

Built with Rust and Tauri, on top of [rclone](https://rclone.org). Licensed under
[Apache 2.0](LICENSE).
