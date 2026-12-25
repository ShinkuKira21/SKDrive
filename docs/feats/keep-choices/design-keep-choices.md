# Keep choices

**Status:** Idea. The choices are decided, but how they will work has not been designed.

Each file or folder gets one of four choices:

- **Keep on this PC**
- **Keep for 30 days**. The 30 days count from when the file was last opened, in any app.
- **Automatic**. This is how everything starts.
- **Cloud only**. The download time is shown before this is chosen.

[Interface](../interface/design-interface.md#policy-choices) says how they are shown and chosen.

## To be designed

- Where kept files live, and how they stay in step with Google. rclone's buffer is a waiting
  room, not a place to keep files.
- How SKDrive learns that another app opened a file. If it can't tell, the file stays.
- What happens when a file changes in both places.
- What happens after a crash.

Source: CJB knowledge `db0bff35-bfc6-40e7-b681-0370d28d895d`, revision 4.

---

*Last updated: 25 December 2026. Author(s): ShinkuKira21.*
*This document is a placeholder.*
