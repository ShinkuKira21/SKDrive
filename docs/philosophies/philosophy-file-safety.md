# File safety

Nobody should lose a file by trusting SKDrive. Every change that reads, moves, uploads or
deletes files keeps these rules.

## In the app

1. Say a file is on Google only when rclone has recorded a finished upload. When in doubt,
   say unknown.
2. Never delete an original before its copy is confirmed at the final destination. The
   buffer is not the final destination.
3. Assume a forced shutdown can happen at any moment. Save the app's own state by writing a
   new file, flushing it, then renaming it into place.
4. Check free space for the whole job before starting it, including the buffer.
5. Say plainly when a move is really a copy followed by a delete.

## While developing

6. Test only with files the test made, in a folder made for the test. Never test in a shared
   folder.
7. Never print, log or commit rclone's configuration file. It holds the Google sign-in.
8. Don't restart a mount while an upload is waiting or running, unless the person whose
   files they are agrees.

Source: CJB knowledge `fbe1ee01-979d-4fbc-ba21-f25bde16afab`, revision 1.

---

*Last updated: 25 December 2026. Author(s): ShinkuKira21.*
*This document is a philosophy.*
